import { useState } from "react";
import type { ProcGroup } from "../types";
import { formatMem } from "../format";

type SortKey = "name" | "count" | "memory_mb" | "category";

interface ProcessTableProps {
  groups: ProcGroup[];
  usedMb: number;
  onKillGroup: (name: string, count: number, memoryMb: number) => void;
  onKillAll: () => void;
}

function ProcessTable({ groups, usedMb, onKillGroup, onKillAll }: ProcessTableProps) {
  const [sortKey, setSortKey] = useState<SortKey>("memory_mb");
  const [sortDir, setSortDir] = useState<1 | -1>(-1);

  function toggleSort(key: SortKey) {
    if (key === sortKey) {
      setSortDir((d) => (d === 1 ? -1 : 1));
    } else {
      setSortKey(key);
      setSortDir(-1);
    }
  }

  function sortIndicator(key: SortKey): string {
    if (key !== sortKey) return "";
    return sortDir === 1 ? " ▲" : " ▼";
  }

  const sorted = [...groups].sort((a, b) => {
    let cmp: number;
    if (sortKey === "name") cmp = a.name.localeCompare(b.name);
    else if (sortKey === "category") cmp = a.category.localeCompare(b.category);
    else cmp = a[sortKey] - b[sortKey];
    return cmp * sortDir;
  });

  return (
    <table className="process-table">
      <thead>
        <tr>
          <th onClick={() => toggleSort("name")}>프로세스명{sortIndicator("name")}</th>
          <th onClick={() => toggleSort("count")}>개수{sortIndicator("count")}</th>
          <th onClick={() => toggleSort("memory_mb")}>RAM{sortIndicator("memory_mb")}</th>
          <th onClick={() => toggleSort("memory_mb")}>점유율{sortIndicator("memory_mb")}</th>
          <th onClick={() => toggleSort("category")} className="th-category">
            <div className="th-category-inner">
              <button
                className="kill-all-btn"
                onClick={(e) => {
                  e.stopPropagation();
                  onKillAll();
                }}
              >
                모두Kill
              </button>
              <span>분류{sortIndicator("category")}</span>
            </div>
          </th>
          <th>Kill</th>
        </tr>
      </thead>
      <tbody>
        {sorted.map((g) => {
          const pct = usedMb > 0 ? (g.memory_mb / usedMb) * 100 : 0;
          const locked = g.category === "locked";
          return (
            <tr key={g.name}>
              <td title={g.path || undefined}>{g.name}</td>
              <td>{g.count}</td>
              <td>{formatMem(g.memory_mb)}</td>
              <td>
                <div className="bar-track">
                  <div
                    className={`bar-fill ${locked ? "bar-locked" : "bar-reclaimable"}`}
                    style={{ width: `${Math.min(pct, 100)}%` }}
                  />
                </div>
              </td>
              <td>{locked ? "🔒" : "🟢"}</td>
              <td>
                {locked ? (
                  <span className="kill-locked">🔒</span>
                ) : (
                  <button onClick={() => onKillGroup(g.name, g.count, g.memory_mb)}>
                    Kill
                  </button>
                )}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

export default ProcessTable;
