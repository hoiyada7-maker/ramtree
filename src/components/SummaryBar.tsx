import type { MemSnapshot } from "../types";
import { formatMem } from "../format";

interface IntervalOption {
  label: string;
  value: number;
}

interface SummaryBarProps {
  snapshot: MemSnapshot | null;
  autoInterval: number;
  intervalOptions: IntervalOption[];
  onIntervalChange: (value: number) => void;
  onRefresh: () => void;
}

function usedColorClass(pct: number): string {
  if (pct < 70) return "stat-good";
  if (pct < 90) return "stat-warn";
  return "stat-bad";
}

function SummaryBar({
  snapshot,
  autoInterval,
  intervalOptions,
  onIntervalChange,
  onRefresh,
}: SummaryBarProps) {
  return (
    <div className="summary-bar">
      <div className="summary-stats">
        {snapshot ? (
          <>
            <span className="stat">전체 {formatMem(snapshot.total_mb)}</span>
            <span className={`stat ${usedColorClass(snapshot.used_pct)}`}>
              사용 {formatMem(snapshot.used_mb)} ({snapshot.used_pct.toFixed(0)}%)
            </span>
            <span className="stat">가용 {formatMem(snapshot.avail_mb)}</span>
            <span className="stat tag-reclaimable">
              🟢 회수 가능 {formatMem(snapshot.reclaimable_mb)}
            </span>
            <span className="stat tag-locked">
              🔴 시스템 {formatMem(snapshot.locked_mb)}
            </span>
            <span className="stat tag-kernel">
              ⚙️ 프로세스 외 {formatMem(snapshot.other_mb)}
            </span>
            <span className="stat tag-kernel">
              커널 (비페이지드 {formatMem(snapshot.kernel_nonpaged_mb)} / 페이지드{" "}
              {formatMem(snapshot.kernel_paged_mb)})
            </span>
          </>
        ) : (
          <span className="stat">로딩 중...</span>
        )}
      </div>
      <div className="summary-controls">
        <button onClick={onRefresh}>새로고침</button>
        <label className="interval-select">
          자동:
          <select
            value={autoInterval}
            onChange={(e) => onIntervalChange(Number(e.target.value))}
          >
            {intervalOptions.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>
        </label>
      </div>
    </div>
  );
}

export default SummaryBar;
