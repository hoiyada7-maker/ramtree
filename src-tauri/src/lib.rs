use serde::Serialize;
use std::collections::HashMap;
use sysinfo::{Pid, System};
use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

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

/// "프로세스 외" 영역의 내역을 PDH 성능 카운터로 세분화한다.
/// 여기서 쓰는 카운터는 전부 순간값(RAWCOUNT)이라 1회 수집으로 유효한 값이 나온다
/// (증가율 계산이 필요한 카운터와 달리 두 번 샘플링할 필요가 없다).
mod perf {
    use windows::core::PCWSTR;
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT_COUNTERVALUE,
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
    };

    #[derive(Default)]
    pub struct Detail {
        /// GPU가 시스템 RAM에서 잠근 공유 메모리 (내장 그래픽에서 특히 크다)
        pub gpu_shared: u64,
        /// 페이지드 풀 중 실제로 물리 RAM에 상주 중인 부분
        pub paged_pool_resident: u64,
        /// 파일 시스템 캐시 중 상주분
        pub system_cache: u64,
        /// 드라이버 + 커널 코드 상주분
        pub driver_code: u64,
        /// 수정된 페이지 목록 (아직 디스크에 안 쓴 더티 페이지)
        pub modified: u64,
    }

    // 로케일과 무관하게 영문 카운터 경로를 쓰려면 PdhAddEnglishCounterW를 써야 한다.
    const SINGLE_PATHS: [&str; 5] = [
        "\\Memory\\Pool Paged Resident Bytes",
        "\\Memory\\System Cache Resident Bytes",
        "\\Memory\\System Driver Resident Bytes",
        "\\Memory\\System Code Resident Bytes",
        "\\Memory\\Modified Page List Bytes",
    ];
    const GPU_PATH: &str = "\\GPU Process Memory(*)\\Shared Usage";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Query(PDH_HQUERY);
    impl Drop for Query {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.0);
            }
        }
    }

    /// 와일드카드 카운터의 모든 인스턴스 값을 합산. 실패하면 0.
    unsafe fn sum_instances(counter: PDH_HCOUNTER) -> u64 {
        let mut size: u32 = 0;
        let mut count: u32 = 0;
        // 1차 호출로 필요한 버퍼 크기만 알아낸다 (PDH_MORE_DATA 반환).
        unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut size, &mut count, None) };
        if size == 0 {
            return 0;
        }
        // PDH_FMT_COUNTERVALUE_ITEM_W는 8바이트 정렬이 필요하므로 u64 버퍼로 확보한다.
        let mut buf = vec![0u64; (size as usize + 7) / 8];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut size, &mut count, Some(items))
        };
        if status != 0 {
            return 0;
        }
        let slice = unsafe { std::slice::from_raw_parts(items, count as usize) };
        slice
            .iter()
            .filter(|item| item.FmtValue.CStatus == 0)
            .map(|item| unsafe { item.FmtValue.Anonymous.largeValue }.max(0) as u64)
            .sum()
    }

    /// 카운터를 못 붙이거나 수집에 실패한 항목은 0으로 둔다 (앱 동작은 그대로 유지).
    pub fn detail() -> Detail {
        let mut detail = Detail::default();
        unsafe {
            let mut handle = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) != 0 {
                return detail;
            }
            let query = Query(handle);

            let mut counters = [PDH_HCOUNTER::default(); SINGLE_PATHS.len()];
            for (i, path) in SINGLE_PATHS.iter().enumerate() {
                let w = wide(path);
                PdhAddEnglishCounterW(query.0, PCWSTR(w.as_ptr()), 0, &mut counters[i]);
            }
            let gpu_w = wide(GPU_PATH);
            let mut gpu = PDH_HCOUNTER::default();
            let gpu_ok = PdhAddEnglishCounterW(query.0, PCWSTR(gpu_w.as_ptr()), 0, &mut gpu) == 0;

            if PdhCollectQueryData(query.0) != 0 {
                return detail;
            }

            let mut values = [0u64; SINGLE_PATHS.len()];
            for (i, counter) in counters.iter().enumerate() {
                if counter.is_invalid() {
                    continue;
                }
                let mut value = PDH_FMT_COUNTERVALUE::default();
                if PdhGetFormattedCounterValue(*counter, PDH_FMT_LARGE, None, &mut value) == 0
                    && value.CStatus == 0
                {
                    values[i] = value.Anonymous.largeValue.max(0) as u64;
                }
            }
            detail.paged_pool_resident = values[0];
            detail.system_cache = values[1];
            detail.driver_code = values[2] + values[3];
            detail.modified = values[4];

            if gpu_ok {
                detail.gpu_shared = sum_instances(gpu);
            }
        }
        detail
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

/// PID의 실행 파일 전체 경로. System·Registry 등 보호된 프로세스는 열 수 없어 빈 문자열.
fn exe_path(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(handle);
        if ok {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

#[derive(Serialize)]
pub struct ProcGroup {
    name: String,
    count: u32,
    memory_mb: u64,
    pids: Vec<u32>,
    category: String,
    // 같은 이름의 프로세스는 한 그룹이므로 경로는 대표 1개 (열리는 첫 PID 기준).
    path: String,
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
    // ↓ other_mb의 내역. 합계가 other_mb를 넘을 수 있는 항목은 없지만
    //   카운터 특성상 완전히 일치하지도 않아 나머지는 unexplained_mb로 남긴다.
    gpu_shared_mb: u64,
    paged_pool_resident_mb: u64,
    system_cache_mb: u64,
    driver_code_mb: u64,
    modified_mb: u64,
    unexplained_mb: u64,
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
            // 보호된 프로세스만 있는 그룹에서 전수 조회하지 않도록 앞쪽 몇 개만 시도.
            let path = pids
                .iter()
                .take(5)
                .map(|&pid| exe_path(pid))
                .find(|p| !p.is_empty())
                .unwrap_or_default();
            ProcGroup {
                count: pids.len() as u32,
                name,
                memory_mb,
                pids,
                category,
                path,
            }
        })
        .collect();
    groups.sort_by(|a, b| b.memory_mb.cmp(&a.memory_mb));

    let other_mb = used_mb.saturating_sub(reclaimable_mb + locked_mb);

    let detail = perf::detail();
    let gpu_shared_mb = detail.gpu_shared / 1024 / 1024;
    let paged_pool_resident_mb = detail.paged_pool_resident / 1024 / 1024;
    let system_cache_mb = detail.system_cache / 1024 / 1024;
    let driver_code_mb = detail.driver_code / 1024 / 1024;
    let modified_mb = detail.modified / 1024 / 1024;
    // 비페이지드 풀은 전량 상주하므로 kernel_nonpaged_mb를 그대로 내역에 포함한다.
    let accounted_mb = gpu_shared_mb
        + kernel_nonpaged_mb
        + paged_pool_resident_mb
        + system_cache_mb
        + driver_code_mb
        + modified_mb;
    let unexplained_mb = other_mb.saturating_sub(accounted_mb);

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
        gpu_shared_mb,
        paged_pool_resident_mb,
        system_cache_mb,
        driver_code_mb,
        modified_mb,
        unexplained_mb,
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

    #[test]
    fn pdh_reads_memory_detail() {
        let d = perf::detail();
        // 이 카운터들은 어떤 윈도우에서도 0일 수 없다 — 0이면 카운터 경로/로케일 문제.
        assert!(d.paged_pool_resident > 0, "페이지드 풀 상주 0");
        assert!(d.system_cache > 0, "시스템 캐시 0");
        assert!(d.driver_code > 0, "드라이버·코드 0");
        println!(
            "GPU공유 {}MB / 페이지드풀상주 {}MB / 캐시 {}MB / 드라이버·코드 {}MB / 수정됨 {}MB",
            d.gpu_shared / 1048576,
            d.paged_pool_resident / 1048576,
            d.system_cache / 1048576,
            d.driver_code / 1048576,
            d.modified / 1048576,
        );
    }

    #[test]
    fn exe_path_resolves_self() {
        let path = exe_path(std::process::id());
        assert!(path.to_lowercase().ends_with(".exe"), "경로 추출 실패: {path}");
    }
}
