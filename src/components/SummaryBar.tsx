import { useState } from "react";
import type { MemSnapshot } from "../types";
import { formatMem } from "../format";
import { otherBreakdown } from "../otherBreakdown";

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
  const [showOther, setShowOther] = useState(false);
  const items = otherBreakdown(snapshot);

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
            <button
              className="stat tag-kernel stat-toggle"
              onClick={() => setShowOther((v) => !v)}
            >
              ⚙️ 프로세스 외 {formatMem(snapshot.other_mb)} {showOther ? "▲" : "▼"}
            </button>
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
      {showOther && snapshot && (
        <ul className="other-breakdown">
          {items.map((item) => (
            <li key={item.key} title={item.hint}>
              <span
                className="other-swatch"
                style={{ background: `hsl(${item.hue}, 30%, 66%)` }}
              />
              <span className="other-label">{item.label}</span>
              <span className="other-value">{formatMem(item.mb)}</span>
              <span className="other-pct">
                {snapshot.total_mb > 0
                  ? `${((item.mb / snapshot.total_mb) * 100).toFixed(1)}%`
                  : ""}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export default SummaryBar;
