export interface ProcGroup {
  name: string;
  count: number;
  memory_mb: number;
  pids: number[];
  category: "locked" | "reclaimable";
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
  groups: ProcGroup[];
}

export interface KillResult {
  killed: number;
  failed: number;
}
