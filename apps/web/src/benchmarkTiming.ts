const enabled = typeof window !== 'undefined' && new URLSearchParams(window.location.search).get('cbc-benchmark') === '1';
let activeGeneration = 0;
const marked = new Set<string>();

export function beginBenchmark(generation: number): void {
  if (!enabled) return;
  for (const name of marked) performance.clearMarks(name);
  marked.clear();
  activeGeneration = generation;
  benchmarkMark(generation, 'import_start');
}

export function benchmarkMark(generation: number, step: string): void {
  if (!enabled || generation !== activeGeneration) return;
  const name = `cbc-benchmark:${generation}:${step}`;
  if (marked.has(name)) return;
  performance.mark(name);
  marked.add(name);
}

export function benchmarkEnabled(generation: number): boolean {
  return enabled && generation === activeGeneration;
}
