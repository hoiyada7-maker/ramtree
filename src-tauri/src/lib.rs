use serde::Serialize;
use std::collections::HashMap;
use sysinfo::{Pid, System};
use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// 핸들 없이 전체 프로세스의 워킹셋을 조회 (작업관리자와 동일한 커널 조회 방식).
/// sysinfo의 핸들 기반 방식은 SYSTEM 계정 프로세스에서 실패해 0으로 집계되는 문제가 있다.
mod ntmem {
    use std::collections::HashMap;

    // SYSTEM_PROCESS_INFORMATION의 x64 레이아웃 (winternl.h, Vista 이후 고정).
    // working_set_size까지만 필요하므로 이후 필드는 생략.
    #[repr(C)]
    #[allow(dead_code)]
    struct SystemProcessInfo {
        next_entry_offset: u32,
        number_of_threads: u32,
        working_set_private_size: i64,
        hard_fault_count: u32,
        number_of_threads_high_watermark: u32,
        cycle_time: u64,
        create_time: i64,
        user_time: i64,
        kernel_time: i64,
        image_name: [u8; 16], // UNICODE_STRING
        base_priority: i32,
        unique_process_id: usize,
        inherited_from_unique_process_id: usize,
        handle_count: u32,
        session_id: u32,
        unique_process_key: usize,
        peak_virtual_size: usize,
        virtual_size: usize,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(
            class: u32,
            info: *mut core::ffi::c_void,
            len: u32,
            ret_len: *mut u32,
        ) -> i32;
    }

    const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
    const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC0000004u32 as i32;

    pub struct NtProc {
        pub pid: u32,
        pub name: String,
        pub ws_bytes: u64,
    }

    /// 전체 프로세스의 (PID, 이름, 워킹셋) 목록. vmmem(WSL)·Memory Compression 등
    /// 핸들을 못 여는 특수 프로세스까지 포함된다. 실패 시 빈 벡터 (호출측 sysinfo 폴백).
    pub fn processes() -> Vec<NtProc> {
        let mut size: u32 = 512 * 1024;
        let buf: Vec<u8> = loop {
            let mut buf = vec![0u8; size as usize];
            let mut needed: u32 = 0;
            let status = unsafe {
                NtQuerySystemInformation(
                    SYSTEM_PROCESS_INFORMATION_CLASS,
                    buf.as_mut_ptr() as *mut _,
                    size,
                    &mut needed,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                size = needed.max(size.saturating_mul(2));
                continue;
            }
            if status != 0 {
                return Vec::new();
            }
            break buf;
        };

        let mut procs = Vec::new();
        let mut offset = 0usize;
        loop {
            if offset + std::mem::size_of::<SystemProcessInfo>() > buf.len() {
                break;
            }
            let info = unsafe { &*(buf.as_ptr().add(offset) as *const SystemProcessInfo) };
            let pid = info.unique_process_id as u32;
            if pid != 0 {
                // image_name은 UNICODE_STRING { len: u16, max: u16, (pad), buf: *const u16 }
                let len = u16::from_le_bytes([info.image_name[0], info.image_name[1]]) as usize;
                let ptr = usize::from_le_bytes(info.image_name[8..16].try_into().unwrap())
                    as *const u16;
                let name = if len >= 2 && !ptr.is_null() {
                    let chars = unsafe { std::slice::from_raw_parts(ptr, len / 2) };
                    String::from_utf16_lossy(chars)
                } else if pid == 4 {
                    "System".to_string()
                } else {
                    format!("pid{pid}")
                };
                procs.push(NtProc {
                    pid,
                    name,
                    ws_bytes: info.working_set_size as u64,
                });
            }
            if info.next_entry_offset == 0 {
                break;
            }
            offset += info.next_entry_offset as usize;
        }
        procs
    }

    pub fn working_sets() -> HashMap<u32, u64> {
        processes().into_iter().map(|p| (p.pid, p.ws_bytes)).collect()
    }
}

// 이 목록에 있으면 "locked" (시스템 필수), 그 외는 "reclaimable".
// 비교는 .exe 제거 + 소문자 기준.
const LOCKED: &[&str] = &[
    "system",
    "secure system",
    "registry",
    "memory compression",
    "idle",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "svchost",
    "fontdrvhost",
    "dwm",
    "sihost",
    "taskhostw",
    "runtimebroker",
    "msmpeng",
    "mpdefendercoreservice",
    "securityhealthservice",
    "audiodg",
    "searchindexer",
    "ctfmon",
    "conhost",
    "explorer",
    "textinputhost",
    "shellexperiencehost",
    "startmenuexperiencehost",
    "searchhost",
    "applicationframehost",
    "systemsettings",
    "wudfhost",
    "dllhost",
    "spoolsv",
    "wmiprvse",
];

fn normalize_name(raw: &str) -> String {
    let lower = raw.to_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

fn categorize(normalized_name: &str) -> &'static str {
    if LOCKED.contains(&normalized_name) {
        "locked"
    } else {
        "reclaimable"
    }
}

#[derive(Serialize)]
pub struct ProcGroup {
    name: String,
    count: u32,
    memory_mb: u64,
    pids: Vec<u32>,
    category: String,
}

#[derive(Serialize)]
pub struct MemSnapshot {
    total_mb: u64,
    avail_mb: u64,
    used_mb: u64,
    used_pct: f64,
    kernel_nonpaged_mb: u64,
    kernel_paged_mb: u64,
    reclaimable_mb: u64,
    locked_mb: u64,
    // 사용 중이지만 프로세스 워킹셋에 안 잡히는 영역 (커널 풀·드라이버 락·캐시·공유 페이지 등)
    other_mb: u64,
    groups: Vec<ProcGroup>,
}

#[derive(Serialize)]
pub struct KillResult {
    killed: u32,
    failed: u32,
}

#[tauri::command]
fn snapshot() -> MemSnapshot {
    let mut mem_status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut mem_status);
    }
    let total_mb = mem_status.ullTotalPhys / 1024 / 1024;
    let avail_mb = mem_status.ullAvailPhys / 1024 / 1024;
    let used_mb = total_mb.saturating_sub(avail_mb);
    let used_pct = if total_mb > 0 {
        used_mb as f64 / total_mb as f64 * 100.0
    } else {
        0.0
    };

    let mut perf_info = PERFORMANCE_INFORMATION {
        cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = K32GetPerformanceInfo(&mut perf_info, perf_info.cb);
    }
    // 페이지 수 * 페이지 크기(바이트)를 먼저 곱한 뒤 MB로 변환 (먼저 나누면 0이 됨)
    let page_size = perf_info.PageSize as u64;
    let kernel_nonpaged_mb = perf_info.KernelNonpaged as u64 * page_size / 1024 / 1024;
    // KernelPaged은 상주(resident) 여부와 무관하게 페이징 풀 전체 크기.
    let kernel_paged_mb = perf_info.KernelPaged as u64 * page_size / 1024 / 1024;

    // 커널 조회(작업관리자 방식)가 기본 — vmmem(WSL)·Memory Compression 등 포함.
    // 실패 시에만 sysinfo 핸들 방식으로 폴백.
    let nt_procs = ntmem::processes();
    let mut grouped: HashMap<String, (u64, Vec<u32>)> = HashMap::new();
    if !nt_procs.is_empty() {
        for p in &nt_procs {
            let name = normalize_name(&p.name);
            let entry = grouped.entry(name).or_insert((0, Vec::new()));
            entry.0 += p.ws_bytes / 1024 / 1024;
            entry.1.push(p.pid);
        }
    } else {
        let mut sys = System::new();
        sys.refresh_all();
        for (pid, process) in sys.processes() {
            let name = normalize_name(&process.name().to_string_lossy());
            let entry = grouped.entry(name).or_insert((0, Vec::new()));
            entry.0 += process.memory() / 1024 / 1024;
            entry.1.push(pid.as_u32());
        }
    }

    let mut reclaimable_mb: u64 = 0;
    let mut locked_mb: u64 = 0;
    let mut groups: Vec<ProcGroup> = grouped
        .into_iter()
        .map(|(name, (memory_mb, pids))| {
            let category = categorize(&name).to_string();
            if category == "locked" {
                locked_mb += memory_mb;
            } else {
                reclaimable_mb += memory_mb;
            }
            ProcGroup {
                count: pids.len() as u32,
                name,
                memory_mb,
                pids,
                category,
            }
        })
        .collect();
    groups.sort_by(|a, b| b.memory_mb.cmp(&a.memory_mb));

    let other_mb = used_mb.saturating_sub(reclaimable_mb + locked_mb);

    MemSnapshot {
        total_mb,
        avail_mb,
        used_mb,
        used_pct,
        kernel_nonpaged_mb,
        kernel_paged_mb,
        reclaimable_mb,
        locked_mb,
        other_mb,
        groups,
    }
}

#[tauri::command]
fn kill_process(pid: u32) -> Result<(), String> {
    let mut sys = System::new();
    sys.refresh_all();
    let sys_pid = Pid::from_u32(pid);
    let process = sys
        .process(sys_pid)
        .ok_or_else(|| "프로세스를 찾을 수 없습니다.".to_string())?;

    let name = normalize_name(&process.name().to_string_lossy());
    if categorize(&name) == "locked" {
        return Err("시스템 필수 프로세스는 종료할 수 없습니다.".to_string());
    }

    if process.kill() {
        Ok(())
    } else {
        Err("프로세스 종료에 실패했습니다.".to_string())
    }
}

#[tauri::command]
fn kill_group(name: String) -> Result<KillResult, String> {
    let normalized = normalize_name(&name);
    if categorize(&normalized) == "locked" {
        return Err("시스템 필수 프로세스는 종료할 수 없습니다.".to_string());
    }

    // vmmem은 WSL/가상머신의 메모리 컨테이너라 일반 kill 불가 — wsl --shutdown으로 회수
    if normalized == "vmmem" || normalized == "vmmemwsl" {
        let status = std::process::Command::new("wsl")
            .arg("--shutdown")
            .status()
            .map_err(|e| format!("wsl --shutdown 실행 실패: {e}"))?;
        if status.success() {
            return Ok(KillResult { killed: 1, failed: 0 });
        }
        return Err("wsl --shutdown이 실패했습니다.".to_string());
    }

    let mut sys = System::new();
    sys.refresh_all();

    let mut killed = 0u32;
    let mut failed = 0u32;
    for (_, process) in sys.processes() {
        if normalize_name(&process.name().to_string_lossy()) == normalized {
            if process.kill() {
                killed += 1;
            } else {
                failed += 1;
            }
        }
    }

    Ok(KillResult { killed, failed })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![snapshot, kill_process, kill_group])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_process_is_locked() {
        assert_eq!(categorize(&normalize_name("svchost.exe")), "locked");
    }

    #[test]
    fn unknown_process_is_reclaimable() {
        assert_eq!(categorize(&normalize_name("claude.exe")), "reclaimable");
    }

    #[test]
    fn name_comparison_is_case_insensitive() {
        assert_eq!(categorize(&normalize_name("Chrome.exe")), "reclaimable");
        assert_eq!(categorize(&normalize_name("Explorer.exe")), "locked");
    }

    #[test]
    fn ntquery_reads_system_processes_without_handles() {
        let procs = ntmem::processes();
        // 자기 자신은 반드시 존재하고 WS > 0, 이름 추출됨
        let me = std::process::id();
        let self_proc = procs.iter().find(|p| p.pid == me).expect("자기 프로세스 미포함");
        assert!(self_proc.ws_bytes > 0, "자기 프로세스 WS가 0");
        assert!(!self_proc.name.is_empty(), "이름 추출 실패");
        // 핸들 방식으로는 못 읽는 SYSTEM(PID 4)도 읽혀야 A안이 유효
        assert!(procs.iter().any(|p| p.pid == 4), "SYSTEM(PID 4) 미포함 — 커널 조회 실패");
        // 프로세스 개수가 상식적인 범위인지 (최소 50개)
        assert!(procs.len() > 50, "프로세스 수 비정상: {}", procs.len());
    }
}
