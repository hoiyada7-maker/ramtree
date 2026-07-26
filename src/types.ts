export interface ProcGroup {
  name: string;
  count: number;
  memory_mb: number;
  pids: number[];
  category: "locked" | "reclaimable";
  /** 대표 실행 파일 경로. 보호된 시스템 프로세스는 빈 문자열. */
  path: string;
}

export interface MemSnapshot {
  total_mb: number;
  avail_mb: number;
  used_mb: number;
  used_pct: number;
  kernel_nonpaged_mb: number;
  kernel_paged_mb: number;
  reclaimable_mb: number;
  locked_mb: number;
  other_mb: number;
  gpu_shared_mb: number;
  paged_pool_resident_mb: number;
  system_cache_mb: number;
  driver_code_mb: number;
  modified_mb: number;
  unexplained_mb: number;
  groups: ProcGroup[];
}

export interface KillResult {
  killed: number;
  failed: number;
}
