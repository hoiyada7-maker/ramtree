import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { KillResult, MemSnapshot } from "./types";
import { formatMem } from "./format";
import { otherBreakdown } from "./otherBreakdown";
import SummaryBar from "./components/SummaryBar";
import ProcessTable from "./components/ProcessTable";
import Treemap from "./components/Treemap";
import "./App.css";

const INTERVAL_OPTIONS = [
  { label: "끔", value: 0 },
  { label: "1초", value: 1000 },
  { label: "2초", value: 2000 },
  { label: "5초", value: 5000 },
];

interface Toast {
  text: string;
  error: boolean;
}

function App() {
  const [snapshot, setSnapshot] = useState<MemSnapshot | null>(null);
  const [autoInterval, setAutoInterval] = useState(2000);
  const [toast, setToast] = useState<Toast | null>(null);
  const fetchingRef = useRef(false);
  const otherItems = useMemo(() => otherBreakdown(snapshot), [snapshot]);

  const fetchSnapshot = useCallback(async () => {
    if (fetchingRef.current) return;
    fetchingRef.current = true;
    try {
      const result = await invoke<MemSnapshot>("snapshot");
      setSnapshot(result);
    } catch (e) {
      setToast({ text: `스냅샷 조회 실패: ${String(e)}`, error: true });
    } finally {
      fetchingRef.current = false;
    }
  }, []);

  useEffect(() => {
    fetchSnapshot();
  }, [fetchSnapshot]);

  useEffect(() => {
    if (autoInterval <= 0) return;
    const id = setInterval(fetchSnapshot, autoInterval);
    return () => clearInterval(id);
  }, [autoInterval, fetchSnapshot]);

  const handleKillGroup = useCallback(
    async (name: string, count: number, memoryMb: number) => {
      const ok = window.confirm(
        `${name} ${count}개 프로세스(${formatMem(memoryMb)})를 종료할까요?`,
      );
      if (!ok) return;
      try {
        const result = await invoke<KillResult>("kill_group", { name });
        setToast({
          text: `${name}: 종료 ${result.killed}개, 실패 ${result.failed}개`,
          error: result.failed > 0,
        });
      } catch (e) {
        setToast({ text: `종료 실패: ${String(e)}`, error: true });
      }
      fetchSnapshot();
    },
    [fetchSnapshot],
  );

  const handleKillAll = useCallback(async () => {
    const targets = (snapshot?.groups ?? []).filter((g) => g.category === "reclaimable");
    if (targets.length === 0) return;
    const totalCount = targets.reduce((sum, g) => sum + g.count, 0);
    const totalMb = targets.reduce((sum, g) => sum + g.memory_mb, 0);
    const ok = window.confirm(
      `회수 가능한 ${targets.length}종류 ${totalCount}개 프로세스(${formatMem(totalMb)})를 모두 종료할까요?`,
    );
    if (!ok) return;
    let killed = 0;
    let failed = 0;
    for (const g of targets) {
      try {
        const result = await invoke<KillResult>("kill_group", { name: g.name });
        killed += result.killed;
        failed += result.failed;
      } catch {
        failed += g.count;
      }
    }
    setToast({ text: `모두 Kill: 종료 ${killed}개, 실패 ${failed}개`, error: failed > 0 });
    fetchSnapshot();
  }, [snapshot, fetchSnapshot]);

  return (
    <main className="app">
      <SummaryBar
        snapshot={snapshot}
        autoInterval={autoInterval}
        intervalOptions={INTERVAL_OPTIONS}
        onIntervalChange={setAutoInterval}
        onRefresh={fetchSnapshot}
      />
      {toast && (
        <div className={`toast ${toast.error ? "toast-error" : "toast-success"}`}>
          {toast.text}
        </div>
      )}
      <div className="content">
        <div className="table-pane">
          <ProcessTable
            groups={snapshot?.groups ?? []}
            usedMb={snapshot?.used_mb ?? 0}
            onKillGroup={handleKillGroup}
            onKillAll={handleKillAll}
          />
        </div>
        <div className="treemap-pane">
          <Treemap
            groups={snapshot?.groups ?? []}
            otherItems={otherItems}
            availMb={snapshot?.avail_mb ?? 0}
            totalMb={snapshot?.total_mb ?? 0}
            onKillGroup={handleKillGroup}
          />
        </div>
      </div>
    </main>
  );
}

export default App;
