import type { MemSnapshot } from "./types";

/** "프로세스 외" 영역을 구성하는 개별 항목. hue는 트리맵 블록 색상(HSL 색조). */
export interface OtherItem {
  key: string;
  label: string;
  mb: number;
  hue: number;
  hint: string;
}

/** 값이 0인 항목은 표시하지 않는다 (카운터를 못 읽은 경우 포함). */
export function otherBreakdown(snapshot: MemSnapshot | null): OtherItem[] {
  if (!snapshot) return [];
  const items: OtherItem[] = [
    {
      key: "gpu",
      label: "🎮 GPU 공유",
      mb: snapshot.gpu_shared_mb,
      hue: 280,
      hint: "GPU가 시스템 RAM에서 잠근 공유 메모리. 내장 그래픽일수록 크다.",
    },
    {
      key: "nonpaged",
      label: "⚙️ 비페이지드 풀",
      mb: snapshot.kernel_nonpaged_mb,
      hue: 25,
      hint: "드라이버가 쓰는 페이징 불가 커널 메모리. 디스크로 내릴 수 없다.",
    },
    {
      key: "paged",
      label: "⚙️ 페이지드 풀(상주)",
      mb: snapshot.paged_pool_resident_mb,
      hue: 45,
      hint: "페이징 가능한 커널 풀 중 지금 물리 RAM에 올라와 있는 부분.",
    },
    {
      key: "cache",
      label: "💾 시스템 캐시",
      mb: snapshot.system_cache_mb,
      hue: 190,
      hint: "파일 시스템 캐시 상주분. 메모리가 부족하면 OS가 알아서 회수한다.",
    },
    {
      key: "driver",
      label: "⚙️ 드라이버·커널 코드",
      mb: snapshot.driver_code_mb,
      hue: 100,
      hint: "드라이버와 커널 코드가 물리 RAM에 상주하는 영역.",
    },
    {
      key: "modified",
      label: "⚙️ 수정된 페이지",
      mb: snapshot.modified_mb,
      hue: 330,
      hint: "아직 디스크에 기록하지 않은 더티 페이지. 곧 정리된다.",
    },
    {
      key: "unexplained",
      label: "❔ 미설명",
      mb: snapshot.unexplained_mb,
      hue: 215,
      hint: "위 카운터로 설명되지 않는 나머지 (비상주 풀·세션 공간·드라이버 락 등).",
    },
  ];
  return items.filter((item) => item.mb > 0);
}
