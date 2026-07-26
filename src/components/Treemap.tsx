import { useEffect, useMemo, useRef, useState } from "react";
import type { HierarchyRectangularNode } from "d3-hierarchy";
import { hierarchy, treemap, treemapSquarify } from "d3-hierarchy";
import type { ProcGroup } from "../types";
import type { OtherItem } from "../otherBreakdown";
import { formatMem } from "../format";

const MAX_GROUPS = 40;
const OTHER_NAME = "기타";

type Category = "reclaimable" | "locked" | "mixed" | "system" | "free";

interface TreemapLeaf {
  name: string;
  memory_mb: number;
  category: Category;
  pids: number[];
  count: number;
  isOther: boolean;
  /** 프로세스 그룹의 대표 실행 파일 경로 */
  path?: string;
  /** "프로세스 외" 항목의 설명 */
  hint?: string;
  /** "프로세스 외" 항목별 색상 */
  hue?: number;
}

type NodeDatum = { name: string; children: TreemapLeaf[] } | TreemapLeaf;

interface TreemapProps {
  groups: ProcGroup[];
  otherItems: OtherItem[];
  availMb: number;
  totalMb: number;
  onKillGroup: (name: string, count: number, memoryMb: number) => void;
}

interface PopoverState {
  leaf: TreemapLeaf;
  x: number;
  y: number;
}

function buildLeaves(
  groups: ProcGroup[],
  otherItems: OtherItem[],
  availMb: number,
): TreemapLeaf[] {
  const sorted = [...groups].sort((a, b) => b.memory_mb - a.memory_mb);
  const top = sorted.slice(0, MAX_GROUPS);
  const rest = sorted.slice(MAX_GROUPS);

  const leaves: TreemapLeaf[] = top.map((g) => ({
    name: g.name,
    memory_mb: g.memory_mb,
    category: g.category,
    pids: g.pids,
    count: g.count,
    isOther: false,
    path: g.path,
  }));

  if (rest.length > 0) {
    const memory_mb = rest.reduce((sum, g) => sum + g.memory_mb, 0);
    const count = rest.reduce((sum, g) => sum + g.count, 0);
    const pids = rest.flatMap((g) => g.pids);
    const hasLocked = rest.some((g) => g.category === "locked");
    const hasReclaimable = rest.some((g) => g.category === "reclaimable");
    const category: Category =
      hasLocked && hasReclaimable ? "mixed" : hasLocked ? "locked" : "reclaimable";
    leaves.push({ name: OTHER_NAME, memory_mb, count, pids, category, isOther: true });
  }

  // 프로세스 외(커널·캐시·드라이버)와 여유 메모리도 블록으로 표시해
  // 트리맵 전체 = 물리 RAM 전체가 되도록 한다 (비중 파악용).
  // 하나의 회색 덩어리로 뭉치면 어디에 쓰이는지 알 수 없으므로 항목별로 쪼갠다.
  for (const item of otherItems) {
    leaves.push({
      name: item.label,
      memory_mb: item.mb,
      category: "system",
      pids: [],
      count: 0,
      isOther: true,
      hint: item.hint,
      hue: item.hue,
    });
  }
  if (availMb > 0) {
    leaves.push({
      name: "여유",
      memory_mb: availMb,
      category: "free",
      pids: [],
      count: 0,
      isOther: true,
    });
  }

  return leaves;
}

function colorFor(category: Category, t: number, hue?: number): string {
  if (category === "locked") {
    const light = 78 - t * 30;
    return `hsl(6, 55%, ${light}%)`;
  }
  if (category === "mixed") {
    const light = 75 - t * 25;
    return `hsl(220, 8%, ${light}%)`;
  }
  if (category === "system") {
    // 프로세스 외 영역: 항목마다 다른 색조 (구분이 목적이라 채도는 낮게)
    const light = 72 - t * 14;
    return `hsl(${hue ?? 215}, 30%, ${light}%)`;
  }
  if (category === "free") {
    // 여유: 아주 옅은 하늘색
    return "hsl(205, 55%, 93%)";
  }
  const light = 80 - t * 35;
  return `hsl(140, 45%, ${light}%)`;
}

function Treemap({ groups, otherItems, availMb, totalMb, onKillGroup }: TreemapProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [popover, setPopover] = useState<PopoverState | null>(null);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const { width, height } = entry.contentRect;
      setSize({ width, height });
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const leaves = useMemo(
    () => buildLeaves(groups, otherItems, availMb),
    [groups, otherItems, availMb],
  );
  const maxMb = useMemo(
    () => leaves.reduce((max, l) => Math.max(max, l.memory_mb), 1),
    [leaves],
  );

  const nodes = useMemo<HierarchyRectangularNode<NodeDatum>[]>(() => {
    if (leaves.length === 0 || size.width === 0 || size.height === 0) return [];

    const root = hierarchy<NodeDatum>({ name: "root", children: leaves })
      .sum((d) => ("memory_mb" in d ? d.memory_mb : 0))
      .sort((a, b) => (b.value ?? 0) - (a.value ?? 0));

    const layout = treemap<NodeDatum>()
      .tile(treemapSquarify)
      .size([size.width, size.height])
      .paddingInner(2)
      .round(true);

    return layout(root).leaves();
  }, [leaves, size]);

  function handleNodeClick(e: React.MouseEvent, leaf: TreemapLeaf) {
    const rect = containerRef.current?.getBoundingClientRect();
    const x = rect ? e.clientX - rect.left : 0;
    const y = rect ? e.clientY - rect.top : 0;
    setPopover({ leaf, x, y });
  }

  return (
    <div className="treemap-container" ref={containerRef}>
      <svg width={size.width} height={size.height}>
        {nodes.map((node) => {
          const leaf = node.data as TreemapLeaf;
          const w = node.x1 - node.x0;
          const h = node.y1 - node.y0;
          const t = maxMb > 0 ? leaf.memory_mb / maxMb : 0;
          const showLabel = w > 40 && h > 18;
          const showSize = showLabel && h > 34;
          return (
            <g
              key={leaf.name}
              transform={`translate(${node.x0}, ${node.y0})`}
              className="treemap-node"
              onClick={(e) => handleNodeClick(e, leaf)}
            >
              <rect
                width={w}
                height={h}
                fill={colorFor(leaf.category, t, leaf.hue)}
                stroke="#fff"
              />
              {showLabel && (
                <text x={4} y={16} className="treemap-label">
                  {leaf.name}
                </text>
              )}
              {showSize && (
                <text x={4} y={30} className="treemap-sublabel">
                  {formatMem(leaf.memory_mb)}
                  {totalMb > 0 &&
                    ` · ${((leaf.memory_mb / totalMb) * 100).toFixed(1)}%`}
                </text>
              )}
            </g>
          );
        })}
      </svg>
      {popover && (
        <div
          className="treemap-popover"
          style={{ left: Math.min(popover.x, Math.max(size.width - 220, 0)), top: popover.y }}
        >
          <div className="treemap-popover-header">
            <strong>{popover.leaf.name}</strong>
            <button className="popover-close" onClick={() => setPopover(null)}>
              닫기
            </button>
          </div>
          <div>
            {formatMem(popover.leaf.memory_mb)}
            {totalMb > 0 &&
              ` (전체의 ${((popover.leaf.memory_mb / totalMb) * 100).toFixed(1)}%)`}
            {popover.leaf.count > 0 && ` / ${popover.leaf.count}개 프로세스`}
          </div>
          {popover.leaf.hint && <div className="treemap-hint">{popover.leaf.hint}</div>}
          {popover.leaf.pids.length > 0 && (
            <div className="treemap-pids">
              PID: {popover.leaf.pids.slice(0, 10).join(", ")}
              {popover.leaf.pids.length > 10 &&
                ` 외 ${popover.leaf.pids.length - 10}개`}
            </div>
          )}
          {!popover.leaf.isOther && (
            <div className="treemap-path" title={popover.leaf.path || undefined}>
              {popover.leaf.path || "경로 확인 불가 (보호된 프로세스)"}
            </div>
          )}
          {!popover.leaf.isOther && popover.leaf.category !== "locked" && (
            <button
              onClick={() => {
                onKillGroup(popover.leaf.name, popover.leaf.count, popover.leaf.memory_mb);
                setPopover(null);
              }}
            >
              그룹 전체 종료
            </button>
          )}
        </div>
      )}
    </div>
  );
}

export default Treemap;
