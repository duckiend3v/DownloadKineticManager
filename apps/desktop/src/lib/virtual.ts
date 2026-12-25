export interface VirtualRangeInput {
  itemCount: number;
  itemHeight: number;
  scrollTop: number;
  viewportHeight: number;
  overscan?: number;
}

export interface VirtualRange {
  startIndex: number;
  endIndex: number;
  offsetTop: number;
  totalHeight: number;
}

export function computeVirtualRange({
  itemCount,
  itemHeight,
  scrollTop,
  viewportHeight,
  overscan = 6,
}: VirtualRangeInput): VirtualRange {
  if (itemCount <= 0 || itemHeight <= 0) {
    return { startIndex: 0, endIndex: 0, offsetTop: 0, totalHeight: 0 };
  }
  const safeScroll = Math.max(0, scrollTop);
  const safeViewport = Math.max(0, viewportHeight);
  const totalHeight = itemCount * itemHeight;
  const firstVisible = Math.floor(safeScroll / itemHeight);
  const lastVisible = Math.ceil((safeScroll + safeViewport) / itemHeight);
  const startIndex = Math.max(0, Math.min(itemCount - 1, firstVisible - overscan));
  const endIndex = Math.min(itemCount, Math.max(startIndex + 1, lastVisible + overscan));
  return {
    startIndex,
    endIndex,
    offsetTop: startIndex * itemHeight,
    totalHeight,
  };
}
