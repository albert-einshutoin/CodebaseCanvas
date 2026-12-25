import { test, expect, type Page } from '@playwright/test';
import { spawn, execFileSync, type ChildProcess } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import type { SystemGraph } from '../src/graph';

const graphPath = process.env.CBC_E2E_GRAPH_PATH;
let root: string, url: string, helper: ChildProcess, graph: SystemGraph;
const checkout = resolve(import.meta.dirname, '../../..');
test.skip(!graphPath, 'Run through web:e2e or provide CBC_E2E_GRAPH_PATH.');
test.beforeAll(async () => {
  root = mkdtempSync(join(tmpdir(), 'canvas source 日本語 '));
  cpSync(join(dirname(dirname(graphPath!)), 'src'), join(root, 'src'), { recursive: true });
  graph = JSON.parse(readFileSync(graphPath!, 'utf8'));
  execFileSync('cargo', ['build', '--locked', '-p', 'codebasecanvas-analyzer', '--bin', 'local-source'], { cwd: checkout });
});
test.beforeEach(async () => {
  helper = spawn(join(checkout, 'target/debug/local-source'), ['--root', root, '--assets', join(checkout, 'apps/web/dist'), '--port', '0'], { stdio: ['ignore', 'pipe', 'pipe'] });
  url = await new Promise<string>((res, rej) => { let output = ''; helper.stdout!.on('data', chunk => { output += String(chunk); const match = /Open (http:\/\/127\.0\.0\.1:\d+\/#local-source=[a-f0-9]+)/.exec(output); if (match) res(match[1]); }); helper.on('error', rej); helper.on('exit', code => rej(new Error(`helper exited ${code}`))); });
});
test.afterEach(() => { helper?.kill(); });
test.afterAll(() => { if (root) rmSync(root, { recursive: true, force: true }); });
async function load(page: Page) { await page.goto(url); await page.locator('#graph-file').setInputFiles(graphPath!); }
async function allow(page: Page) { const permission = page.getByRole('region', { name: 'Local source permission' }); await permission.getByText(/^Local source \/ Cursor/).click(); await permission.getByRole('button', { name: 'Allow selected local repository' }).click(); await expect(permission).toContainText('Allowed:'); }
async function select(page: Page, name = 'POST /auth/login') { await page.getByRole('searchbox', { name: 'Search symbols' }).fill(name); await page.getByRole('list', { name: 'Search results' }).getByRole('button').first().click(); }
const preview = (page: Page) => page.getByRole('dialog', { name: 'Local source preview' });
async function inspect(page: Page, name = 'POST /auth/login') { await page.getByRole('button', { name: `Preview source · Declaration: ${name}`, exact: true }).click(); }

test('source Return discards delayed relation-copy success and rejection without stealing diagram focus', async ({ page }) => {
  await load(page); await allow(page); await select(page, 'AuthService');
  const panel = page.getByRole('complementary', { name: 'Node details' });
  await panel.getByRole('button', { name: 'Select relation: AuthService → Requests token [injects] → TokenRepository', exact: true }).click();
  await page.getByRole('button', { name: 'View this relation with both endpoints', exact: true }).click();
  await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: () => new Promise<void>((resolve, reject) => Object.assign(window, { settleRelationCopy: (ok: boolean) => ok ? resolve() : reject(new Error('HARNESS_DELAY')) })) } }));
  for (const outcome of [true, false]) {
    await panel.getByRole('button', { name: /^Copy relation context:/ }).click();
    await expect(panel).toContainText('Copying relation context:');
    await panel.getByRole('region', { name: 'Selected scope relation', exact: true }).getByRole('button', { name: /^Preview source · Relation evidence/ }).click();
    await expect(preview(page).locator('.source-target-line').first()).toBeVisible();
    await preview(page).getByRole('button', { name: 'Return to diagram', exact: true }).click();
    await page.evaluate(ok => (window as unknown as { settleRelationCopy: (ok: boolean) => void }).settleRelationCopy(ok), outcome);
    await expect(panel.getByText(/^(Copied relation context:|Copy failed for relation)/)).toHaveCount(0);
    await expect(panel.getByRole('textbox')).toHaveCount(0);
    await expect(page.getByRole('group', { name: 'Connected static relation graph', exact: true })).toBeFocused();
  }
});

for (const width of [1440, 390]) for (const mode of ['Module', 'Flow'] as const) test(`${width}px ${mode} relation diagram preserves the originating exploration`, async ({ page }) => {
  await page.setViewportSize({ width, height: width === 390 ? 844 : 900 });
  await load(page); await allow(page);
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  if (mode === 'Flow') {
    await select(page, 'POST /auth/login');
    await page.getByRole('button', { name: 'Open selected endpoint in Flow', exact: true }).click();
  }
  await select(page, 'AuthService');
  if (mode === 'Flow') await page.getByRole('button', { name: 'Expand relations of AuthService', exact: true }).click();
  else {
    await page.getByText('Kind filters within scope', { exact: true }).click();
    await page.getByRole('checkbox', { name: 'Controller', exact: true }).uncheck();
  }
  const panel = page.getByRole('complementary', { name: 'Node details' });
  const title = 'AuthService → Requests token [injects] → TokenRepository';
  const edge = graph.edges.find(e => e.kind === 'injects' && graph.nodes.find(n => n.id === e.from)?.name === 'AuthService')!;
  await panel.getByRole('button', { name: `Select relation: ${title}`, exact: true }).click();
  await panel.getByRole('button', { name: `Copy relation context: ${title}`, exact: true }).click();
  await expect(panel).toContainText(`Copied relation context: ${title}.`);
  const relationContext = await page.evaluate(() => navigator.clipboard.readText());
  expect(relationContext).toContain('N1 -> injects -> N2');
  expect(relationContext).toContain(edge.id);
  const original = page.getByRole('group', { name: mode === 'Module' ? 'Connected static scope graph' : 'Connected static Flow graph', exact: true });
  const oldSVG = await original.elementHandle();
  await original.focus(); await original.press('ArrowRight');
  if (mode === 'Module') {
    const controls = page.getByRole('region', { name: 'Dependency focus controls' });
    await expect(controls).toBeVisible();
    expect(await controls.evaluate(el => getComputedStyle(el).position)).toBe('static');
    await expect(original).toBeInViewport();
  }
  const camera = await original.getAttribute('viewBox');
  const entry = page.getByRole('button', { name: 'View this relation with both endpoints', exact: true });
  await expect(entry).toBeVisible({ timeout: 1500 });
  await expect(page.getByRole('region', { name: 'Selected relation diagram', exact: true })).toHaveCount(0);
  await entry.focus(); await entry.press('Enter');
  const relation = page.getByRole('region', { name: 'Selected relation diagram', exact: true });
  const svg = relation.getByRole('group', { name: 'Connected static relation graph', exact: true });
  await expect(svg.locator('[data-node-id]')).toHaveCount(2); await expect(svg.locator('[data-edge-id]')).toHaveCount(1);
  await expect(svg.locator('[data-edge-id]')).toHaveAttribute('data-edge-id', edge.id);
  await expect(svg.locator('[data-edge-id]')).toHaveAttribute('data-from', edge.from);
  await expect(svg.locator('[data-edge-id]')).toHaveAttribute('data-to', edge.to);
  await expect.poll(() => svg.evaluate(el => {
    const bounds = el.getBoundingClientRect();
    return [...el.querySelectorAll('[data-node-id]')].every(n => { const b = n.getBoundingClientRect(); return b.left >= bounds.left && b.right <= bounds.right && b.top >= bounds.top && b.bottom <= bounds.bottom; });
  })).toBe(true);
  if (width === 1440 && mode === 'Module') {
    await page.setViewportSize({ width: 390, height: 844 });
    await expect.poll(() => svg.evaluate(el => Math.min(...[...el.querySelectorAll('.flow-node-button')].map(button => parseFloat(getComputedStyle(button).fontSize) * button.getBoundingClientRect().width / 206)))).toBeGreaterThanOrEqual(12);
    await page.setViewportSize({ width, height: 900 });
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
  }
  const relationCamera = await svg.getAttribute('viewBox');
  await relation.getByRole('button', { name: 'Inspect selected relation evidence', exact: true }).click();
  await panel.getByRole('region', { name: `Selected ${mode === 'Flow' ? 'Flow' : 'scope'} relation`, exact: true }).getByRole('button', { name: /^Preview source · Relation evidence/ }).click();
  await expect(preview(page).locator('.source-target-line').first()).toBeVisible(); await expect(preview(page)).toContainText(title);
  await preview(page).getByRole('button', { name: 'Return to diagram', exact: true }).click();
  await expect(svg).toBeFocused();
  await expect(panel.getByText(/^Copied relation context:/)).toHaveCount(0);
  await panel.getByRole('button', { name: `Copy relation context: ${title}`, exact: true }).click();
  await expect(panel).toContainText(`Copied relation context: ${title}.`);
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(relationContext);
  await expect(svg).toHaveAttribute('viewBox', relationCamera!);
  await panel.getByRole('button', { name: 'Select relation: AuthService → Import binding use [imports] → TokenRepository', exact: true }).click();
  await expect(svg.locator('[data-edge-id]')).toHaveAttribute('data-kind', 'imports');
  await relation.getByRole('button', { name: `Return to ${mode} exploration`, exact: true }).click();
  await expect(relation).toHaveCount(0); await expect(entry).toBeFocused();
  const restoredCamera = (await original.getAttribute('viewBox'))!.split(' ').map(Number);
  camera!.split(' ').map(Number).forEach((value, i) => expect(restoredCamera[i]).toBeCloseTo(value, 8));
  expect(await oldSVG!.evaluate((el, label) => el === document.querySelector(`[aria-label="${label}"]`), mode === 'Module' ? 'Connected static scope graph' : 'Connected static Flow graph')).toBe(true);
  await expect(page.getByRole('searchbox', { name: 'Search symbols' })).toHaveValue('AuthService');
  if (mode === 'Flow') {
    await expect(page.getByRole('combobox', { name: 'HTTP entry' })).toHaveValue(graph.nodes.find(n => n.name === 'POST /auth/login')!.id);
    await expect(page.getByRole('button', { name: 'Collapse relations of AuthService', exact: true })).toBeVisible();
  } else await expect(page.getByRole('checkbox', { name: 'Controller', exact: true })).not.toBeChecked();
  await expect(original.locator(`[data-edge-id="${edge.id}"]`)).toHaveAttribute('aria-pressed', 'true');
  await entry.click(); await relation.getByRole('button', { name: 'Clear relation selection', exact: true }).click();
  await expect(relation).toHaveCount(0); await expect(page.getByRole('region', { name: 'Selected diagram relation', exact: true })).toHaveCount(0);
  await panel.getByRole('button', { name: `Select relation: ${title}`, exact: true }).click(); await entry.click();
  await page.getByRole('button', { name: mode === 'Module' ? 'I/O Flow View' : 'Module Canvas', exact: true }).click();
  await expect(relation).toHaveCount(0);
  await page.getByRole('button', { name: mode === 'Module' ? 'Module Canvas' : 'I/O Flow View', exact: true }).click();
  await expect(relation).toHaveCount(0); await entry.click();
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await expect(relation).toHaveCount(0); await expect(preview(page)).not.toBeVisible();
  await expect(page.getByRole('region', { name: 'Selected diagram relation', exact: true })).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBe(0);
});

for (const width of [1440, 390]) test(`${width}px canonical relation selection keeps evidence identity and returns without moving the camera`, async ({ page }) => {
  await page.setViewportSize({ width, height: width === 390 ? 844 : 900 });
  await load(page); await allow(page); await select(page, 'AuthService');
  const panel = page.getByRole('complementary', { name: 'Node details' });
  const title = 'AuthService → Requests token [injects] → TokenRepository';
  const edge = graph.edges.find(e => e.kind === 'injects' && graph.nodes.find(n => n.id === e.from)?.name === 'AuthService')!;
  const choose = panel.getByRole('button', { name: `Select relation: ${title}`, exact: true });
  await choose.focus(); await choose.press('Enter');
  const summary = page.getByRole('region', { name: 'Selected diagram relation', exact: true });
  await expect(summary).toContainText(title);
  const canvas = page.getByRole('group', { name: 'Connected static scope graph', exact: true });
  await expect(canvas.locator(`[data-edge-id="${edge.id}"]`)).toHaveAttribute('aria-pressed', 'true');
  await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
  const camera = await canvas.getAttribute('viewBox');
  await summary.getByRole('button', { name: 'Inspect selected relation evidence', exact: true }).click();
  const relation = panel.getByRole('region', { name: 'Selected scope relation', exact: true });
  await expect(relation).toContainText(title);
  await relation.getByRole('button', { name: /^Preview source · Relation evidence/ }).click();
  await expect(preview(page)).toContainText(title);
  const evidence = edge.evidence[0];
  await expect(preview(page)).toContainText(`Recorded target: ${evidence.line}`);
  await expect(preview(page).locator('.source-target-line').first()).toHaveText(readFileSync(join(root, evidence.file!), 'utf8').split(/\r?\n/)[evidence.line! - 1]);
  await preview(page).getByRole('button', { name: 'Return to diagram', exact: true }).click();
  await expect(summary).toBeFocused(); await expect(canvas).toHaveAttribute('viewBox', camera!);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBe(0);
  const box = (await summary.boundingBox())!;
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(await summary.evaluate(el => {
    const r = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
  })).toBe(true);
  expect(box.y + box.height).toBeLessThanOrEqual(width === 390 ? 844 : 900);
  await select(page, 'POST /auth/login');
  await expect(summary).toHaveCount(0); await expect(preview(page)).not.toBeVisible();
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await expect(summary).toHaveCount(0); await expect(panel.getByRole('region', { name: 'Selected scope relation' })).toHaveCount(0);
});

// Keep the real helper grant and preview. Only the host's optional IDE capability
// varies here, so the request and disabled states are both exercised on any OS.
async function cursorCapability(page: Page, cursorAvailable: boolean) {
  await page.route('**/local-source/allow', async route => {
    const response = await route.fetch();
    expect(response.ok()).toBe(true);
    const grant = await response.json();
    const installed = ['MacOS/Cursor', 'Resources/app/out/cli.js'].every(file =>
      statSync(`/Applications/Cursor.app/Contents/${file}`, { throwIfNoEntry: false })?.isFile());
    expect(grant).toMatchObject({ status: 'allowed', cursorAvailable: installed });
    await route.fulfill({ response, json: { ...grant, cursorAvailable } });
  });
}

test('an unavailable Cursor keeps source preview usable and disables the launch action', async ({ page }) => {
  await cursorCapability(page, false);
  await load(page); await allow(page); await select(page); await inspect(page);
  await expect(preview(page)).toContainText('Showing current lines');
  await expect(preview(page).getByRole('button', { name: /^Open in Cursor at line/ })).toBeDisabled();
});

for (const width of [1280, 390]) test(`${width}px diagram to bounded current source and return preserves target/camera`, async ({ page }) => {
  await cursorCapability(page, true);
  await page.setViewportSize({ width, height: width === 390 ? 844 : 720 }); await load(page); await select(page); await inspect(page);
  await expect(preview(page)).toContainText('permission is absent'); await preview(page).getByRole('button', { name: 'Close source preview' }).click();
  await allow(page);
  const node = graph.nodes.find(n => n.name === 'POST /auth/login')!;
  const canvas = page.getByRole('region', { name: 'Module scope diagram' }).locator('svg'); const camera = await canvas.getAttribute('viewBox');
  await inspect(page); await expect(preview(page)).toContainText('Showing current lines'); await expect(preview(page)).toContainText('File matches the snapshot fingerprint');
  const source = readFileSync(join(root, node.file!), 'utf8').split(/\r?\n/);
  const line = preview(page).locator('.source-target-line').first(); await expect(line).toHaveText(source[node.line! - 1]);
  expect(await preview(page).locator('.source-lines li').count()).toBeLessThanOrEqual(120);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await preview(page).getByRole('button', { name: 'Return to diagram' }).click(); await expect(preview(page)).not.toBeVisible();
  await expect(canvas.getByRole('button', { name: 'POST /auth/login [endpoint]', exact: true })).toBeFocused();
  await expect(canvas).toHaveAttribute('viewBox', camera!);
  // Capture the explicit IDE request without launching the real user's editor in automation.
  let opened: object | undefined;
  await page.route('**/local-source/open', async route => { opened = route.request().postDataJSON(); await route.fulfill({ json: { status: 'launch_requested' } }); });
  await inspect(page); await expect(preview(page)).toContainText('Showing current lines'); await preview(page).getByRole('button', { name: `Open in Cursor at line ${node.line}` }).click();
  await expect(preview(page)).toContainText('Cursor launch requested'); expect(opened).toHaveProperty('id');
});

test('selected evidence uses its own recorded position and never contaminates Copy Context', async ({ page }) => {
  await load(page); await allow(page); await select(page, 'AuthController');
  const details = page.getByRole('complementary', { name: 'Node details' });
  await details.getByText(/^Node evidence \(/).click();
  const evidence = graph.nodes.find(n => n.name === 'AuthController')!.evidence.find(e => e.source === 'nestjs')!;
  await details.getByRole('button', { name: /Preview source · Node evidence 1/ }).click();
  await expect(preview(page)).toContainText(evidence.file!); await expect(preview(page)).toContainText(`Recorded target: ${evidence.line}`);
  await preview(page).getByRole('button', { name: 'Close source preview' }).click();
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await details.getByRole('button', { name: 'Copy Context for AuthController', exact: true }).click();
  const context = await page.evaluate(() => navigator.clipboard.readText()); expect(context).not.toContain(root); expect(context).not.toContain('export class AuthController');
});

test('close cancels slow read; reimport revokes root and cannot restore old source', async ({ page }) => {
  await load(page); await allow(page); await select(page);
  let finish!: () => void; const held = new Promise<void>(res => { finish = res; });
  await page.route('**/local-source/read', async route => { await held; await route.fulfill({ json: { id: 999, status: 'ready', file: 'old.ts', line: 1, startLine: 1, lines: ['STALE CONTENT'], snapshotMatch: 'unverified' } }).catch(() => {}); });
  await inspect(page); await expect(preview(page)).toContainText('Reading only'); await preview(page).getByRole('button', { name: 'Close source preview' }).click();
  finish(); await page.unroute('**/local-source/read'); await expect(preview(page)).not.toBeVisible();
  await inspect(page); await expect(preview(page)).toContainText('Showing current lines'); await preview(page).getByRole('button', { name: 'Close source preview' }).click();
  await page.locator('#graph-file').setInputFiles(graphPath!); await expect(page.getByRole('region', { name: 'Local source permission' })).toContainText('not authorized');
  await select(page); await inspect(page); await expect(preview(page)).toContainText('permission is absent'); await expect(preview(page)).not.toContainText('STALE CONTENT');
});

test('missing, line absent, invalid encoding, oversize and file-only states do not substitute source', async ({ page }, testInfo) => {
  const changed = structuredClone(graph); const n = changed.nodes.find(n => n.name === 'POST /auth/login')!;
  const original = readFileSync(join(root, n.file!));
  try {
    for (const [body, expected] of [[Buffer.from([255]), 'not valid UTF-8'], [Buffer.alloc(1024 * 1024 + 1, 65), 'exceeds the 1 MiB']] as const) {
      writeFileSync(join(root, n.file!), body); await load(page); await allow(page); await select(page); await inspect(page); await expect(preview(page)).toContainText(expected); await preview(page).getByRole('button', { name: 'Close source preview' }).click();
    }
    rmSync(join(root, n.file!)); await load(page); await allow(page); await select(page); await inspect(page); await expect(preview(page)).toContainText('missing or has been deleted'); await preview(page).getByRole('button', { name: 'Close source preview' }).click();
    writeFileSync(join(root, n.file!), original);
    n.line = 99999; n.endLine = undefined;
    const invalid = testInfo.outputPath('line-absent.json'); writeFileSync(invalid, JSON.stringify(changed));
    await page.locator('#graph-file').setInputFiles(invalid); await allow(page); await select(page); await inspect(page); await expect(preview(page)).toContainText('recorded line or end line is absent');
    await preview(page).getByRole('button', { name: 'Close source preview' }).click();
    n.line = undefined;
    const noLine = testInfo.outputPath('no-line.json'); writeFileSync(noLine, JSON.stringify(changed));
    await page.locator('#graph-file').setInputFiles(noLine); await allow(page); await select(page); await inspect(page); await expect(preview(page)).toContainText('No source lines were substituted'); await expect(preview(page).locator('.source-lines')).toHaveCount(0);
    await expect(preview(page).getByRole('button', { name: 'Open file in Cursor (no line recorded)' })).toBeVisible();
  } finally { writeFileSync(join(root, n.file!), original); }
});


test('first permission is independent of the tab clock and revocation failure stays explicit', async ({ page }) => {
  await page.addInitScript(() => { Date.now = () => 1; });
  await load(page); await allow(page);
  const permission = page.getByRole('region', { name: 'Local source permission' });
  let finish!: () => void; const held = new Promise<void>(res => { finish = res; }); let keepalives = 0;
  page.on('request', request => { if (request.url().endsWith('/local-source/keepalive')) keepalives++; });
  await page.clock.install();
  await page.route('**/local-source/revoke', async route => { await held; await route.fulfill({ status: 503, json: { error: 'network_error' } }).catch(() => {}); });
  await permission.getByRole('button', { name: 'Revoke local source access' }).click();
  await expect(permission).toContainText('Revoking local permission');
  await page.clock.runFor(20_000); expect(keepalives).toBe(0);
  finish(); await expect(permission).toContainText('revocation was not confirmed');
  await expect(permission).not.toContainText('Permission revoked.');
});
