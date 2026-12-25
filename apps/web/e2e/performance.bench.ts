import { readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { test, expect } from '@playwright/test';
import { browserDurations } from './benchmark.metrics';

type Input = { profiles: { name: string; graphPath: string; graphHash: string; graphBytes: number; nodes: number; edges: number }[]; output: string; trials: number };
const inputPath = process.env.CBC_BENCH_INPUT;
if (!inputPath) throw new Error('CBC_BENCH_INPUT is required');
const input = JSON.parse(readFileSync(inputPath, 'utf8')) as Input;

test('production File input and matching Module SVG render', async ({ browser }) => {
  test.setTimeout(13 * 60_000);
  const result: Record<string, unknown[]> = {};
  const save = () => writeFileSync(input.output, JSON.stringify(result, null, 2));
  for (const profile of input.profiles) {
    result[profile.name] = [];
    for (let trial = 0; trial < input.trials; trial++) {
      const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1, serviceWorkers: 'block' });
      const page = await context.newPage();
      let timer: ReturnType<typeof setTimeout> | undefined;
      try {
        const bytes = readFileSync(profile.graphPath);
        const graphHash = createHash('sha256').update(bytes).digest('hex');
        if (graphHash !== profile.graphHash) throw new Error('Graph file/hash mismatch');
        const graph = JSON.parse(bytes.toString('utf8')) as {
          nodes: { kind: string; name: string; id: string }[];
          edges: { from: string; to: string; id: string }[];
        };
        // Independent oracle for the first, unfiltered overview page.
        const compare = (a: string, b: string) => a < b ? -1 : a > b ? 1 : 0;
        const modules = graph.nodes.filter(n => n.kind === 'module')
          .sort((a, b) => compare(a.name, b.name) || compare(a.id, b.id)).slice(0, 24).map(n => n.id);
        const relations = graph.edges.filter(e => modules.includes(e.from) && modules.includes(e.to)).slice(0, 48).map(e => e.id);
        expect(modules.length).toBeGreaterThan(0);
        await page.goto('http://127.0.0.1:4187/?cbc-benchmark=1');
        const measured = async () => {
          await page.locator('#graph-file').setInputFiles(profile.graphPath);
          await page.waitForFunction(() => performance.getEntriesByName('cbc-benchmark:1:render_end', 'mark').length === 1, undefined, { timeout: 60_000 });
          await expect(page.getByRole('heading', { name: 'Graph loaded and validated' })).toBeVisible();
          const svg = page.getByRole('group', { name: 'Connected static scope graph', exact: true });
          await expect(svg).toBeInViewport();
          const drawn = await svg.evaluate(el => {
            const viewport = el.getBoundingClientRect();
            function checkFit(item: Element) {
              const box = item.getBoundingClientRect();
              if (!item.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })
                || box.left < viewport.left || box.right > viewport.right || box.top < viewport.top || box.bottom > viewport.bottom
                || !(box.width || box.height)) throw new Error('Hidden or out-of-bounds Module SVG element');
            }
            const nodes = Array.from(el.querySelectorAll('.flow-node'), n => {
              checkFit(n.querySelector('button')!);
              return n.getAttribute('data-node-id');
            });
            const edges = Array.from(el.querySelectorAll('.flow-edge'), e => {
              const line = e.querySelector<SVGPathElement>('.flow-edge-line')!;
              checkFit(line);
              const style = getComputedStyle(line);
              if (!line.getTotalLength() || style.stroke === 'none' || !parseFloat(style.strokeWidth) || !Number(style.strokeOpacity)) {
                throw new Error('Missing Module SVG stroke');
              }
              return e.getAttribute('data-edge-id');
            });
            return { nodes, edges };
          });
          expect(drawn.nodes).toEqual(modules);
          expect(drawn.edges).toEqual(relations);
          const display = { nodes: drawn.nodes.length, edges: drawn.edges.length };
          const marks = await page.evaluate(() => performance.getEntriesByType('mark').map(entry => ({ name: entry.name, startTime: entry.startTime })));
          return { status: 'OK', trial, graphHash: profile.graphHash, graphBytes: profile.graphBytes, nodes: profile.nodes, edges: profile.edges,
            display, timings: browserDurations(marks, 1) };
        };
        const value = await Promise.race([measured(), new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error('Web import/render timeout 60s')), 60_000); })]);
        result[profile.name].push(value);
      } catch (error) {
        result[profile.name].push({ status: 'FAILED', trial, graphHash: profile.graphHash, reason: String(error) });
      } finally {
        if (timer) clearTimeout(timer);
        await context.close();
        save();
      }
    }
  }
  for (const profile of input.profiles) expect(result[profile.name].every(value => (value as {status: string}).status === 'OK')).toBe(true);
});
