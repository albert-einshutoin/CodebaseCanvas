import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import type { SystemGraph } from '../src/graph';

const graphPath = process.env.CBC_E2E_GRAPH_PATH;
if (!graphPath) throw new Error('CBC_E2E_GRAPH_PATH is required');
const graph = JSON.parse(readFileSync(graphPath, 'utf8')) as SystemGraph;
const auth = graph.nodes.find(n => n.name === 'AuthService')!;
const token = graph.nodes.find(n => n.name === 'TokenRepository')!;
const injects = graph.edges.find(e => e.from === auth.id && e.to === token.id && e.kind === 'injects')!;
const imports = graph.edges.find(e => e.from === auth.id && e.to === token.id && e.kind === 'imports')!;
const panel = (page: Page) => page.getByRole('complementary', { name: 'Node details' });
const copy = (page: Page) => panel(page).getByRole('button', { name: /^Copy relation context:/ });
async function load(page: Page) { await page.goto('/'); await page.locator('#graph-file').setInputFiles(graphPath!); }
async function select(page: Page) {
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('AuthService');
  await page.getByRole('list', { name: 'Search results' }).getByRole('button').filter({ hasText: auth.id }).click();
}
async function relation(page: Page, kind: 'injects' | 'imports' = 'injects') {
  await panel(page).getByRole('button', { name: `Select relation: AuthService → ${kind === 'injects' ? 'Requests token' : 'Import binding use'} [${kind}] → TokenRepository`, exact: true }).click();
}

for (const width of [1440, 390]) test(`${width}px explicit edge-only copy and manual denial preserve exploration`, async ({ page, context, baseURL }) => {
  await page.setViewportSize({ width, height: width === 390 ? 844 : 900 });
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: baseURL! });
  await load(page); await select(page); await relation(page);
  const svg = page.getByRole('group', { name: 'Connected static scope graph', exact: true });
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const camera = await svg.getAttribute('viewBox');
  await copy(page).focus(); await copy(page).press('Enter');
  await expect(panel(page)).toContainText('Copied relation context:');
  const markdown = await page.evaluate(() => navigator.clipboard.readText());
  expect(markdown).toContain('# CodebaseCanvas Relation Context');
  expect(markdown).toContain('N1 -> injects -> N2');
  expect(markdown).toContain('source=nestjs; confidence=confirmed; file="src/auth/auth\\.service\\.ts"; line=6');
  await expect(page.getByRole('searchbox', { name: 'Search symbols' })).toHaveValue('AuthService');
  await expect(svg).toHaveAttribute('viewBox', camera!);
  await page.getByRole('button', { name: 'View this relation with both endpoints', exact: true }).click();
  await expect(panel(page).getByText(/^Copied relation context:/)).toHaveCount(0);
  await copy(page).click(); await expect(panel(page)).toContainText('Copied relation context:');
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(markdown);
  await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async () => { throw new Error('HARNESS_DENIAL'); } } }));
  await copy(page).click();
  const manual = panel(page).getByRole('textbox', { name: /^Relation context for/ });
  await expect(manual).toHaveValue(markdown); await manual.focus();
  expect(await manual.evaluate(el => (el as HTMLTextAreaElement).selectionEnd - (el as HTMLTextAreaElement).selectionStart)).toBe(markdown.length);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBe(0);
  await page.getByRole('button', { name: 'Return to Module exploration', exact: true }).click();
  await expect(manual).toHaveCount(0);
  // A diagram edge selection alone must not silently select its source node.
  await page.getByRole('button', { name: 'Close details / clear selection', exact: true }).click();
  await svg.locator(`[data-edge-id="${injects.id}"]`).press('Enter');
  await expect(copy(page)).toBeVisible();
  await expect(panel(page).getByRole('button', { name: /^Copy Context for/ })).toHaveCount(0);
});

test('late clipboard settlements cannot publish for a different relation, frame, mode, clear or import', async ({ page }) => {
  await load(page); await select(page); await relation(page);
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: () => new Promise<void>((resolve, reject) => { Object.assign(window, { settleCopy: (ok: boolean) => ok ? resolve() : reject(new Error('HARNESS_DELAY')) }); }) } });
  });
  for (const transition of ['edge', 'frame', 'return', 'mode', 'clear', 'import'] as const) {
    if (transition === 'import') { await select(page); await relation(page); }
    await copy(page).click(); await expect(panel(page)).toContainText('Copying relation context:');
    if (transition === 'edge') await relation(page, 'imports');
    if (transition === 'frame') await page.getByRole('button', { name: 'View this relation with both endpoints', exact: true }).click();
    if (transition === 'return') await page.getByRole('button', { name: 'Return to Module exploration', exact: true }).click();
    if (transition === 'mode') {
      await page.getByRole('button', { name: 'I/O Flow View', exact: true }).click();
      await page.getByRole('button', { name: 'Module Canvas', exact: true }).click();
    }
    if (transition === 'clear') await page.getByRole('button', { name: 'Close details / clear selection', exact: true }).click();
    if (transition === 'import') await page.locator('#graph-file').setInputFiles(graphPath!);
    await page.evaluate(ok => (window as unknown as { settleCopy: (ok: boolean) => void }).settleCopy(ok), transition !== 'frame');
    await expect(panel(page).getByText(/^(Copied relation context:|Copy failed for relation)/)).toHaveCount(0);
    await expect(panel(page).getByRole('textbox')).toHaveCount(0);
  }
  expect(imports.kind).toBe('imports');
});
