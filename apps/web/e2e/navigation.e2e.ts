import { readFileSync, writeFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { canonicalId, type SystemGraph } from '../src/graph';

const graphPath = process.env.CBC_E2E_GRAPH_PATH;
if (!graphPath) throw new Error('CBC_E2E_GRAPH_PATH must name the current CLI output');
const graph = JSON.parse(readFileSync(graphPath, 'utf8')) as { nodes: { id: string; name: string; kind: string; file?: string; line?: number; parentId?: string }[] };
const node = (name: string) => graph.nodes.find(n => n.name === name)!;
const diagram = (page: Page) => page.getByRole('group', { name: 'Connected static scope graph', exact: true });
async function open(page: Page, name: string, kind: string) {
  const canvas = diagram(page);
  const target = canvas.getByRole('button', { name: `${name} [${kind}]`, exact: true });
  await target.focus(); await target.press('Enter');
  await page.getByRole('region', { name: 'Module scope diagram' }).getByRole('button', { name: `Open ${name}`, exact: true }).click();
}

test('overview → Module → Component → route evidence → handler → back; Flow preserves Module scope', async ({ page, context, baseURL }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: baseURL! });
  const errors: string[] = [], requests: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.goto('/'); page.on('request', r => requests.push(r.url()));
  await page.locator('#graph-file').setInputFiles(graphPath!);
  const canvas = diagram(page), breadcrumb = page.getByRole('navigation', { name: 'Scope breadcrumb' });
  await expect(breadcrumb.locator('[aria-current="page"]')).toHaveText('System overview');
  await expect(canvas.locator('.flow-node')).toHaveCount(graph.nodes.filter(n => n.kind === 'module').length);
  expect(await canvas.locator('[data-node-id]').count()).toBeLessThanOrEqual(24);
  await open(page, 'AuthModule', 'module');
  await expect(breadcrumb).toContainText('Module: AuthModule');
  await expect(canvas.getByRole('button', { name: 'UsersService [service]', exact: true })).toHaveCount(1);
  await expect(canvas.locator('.flow-kind-method')).toHaveCount(0);
  await open(page, 'AuthController', 'controller');
  await expect(breadcrumb).toContainText('Component: AuthController');
  await expect(canvas.getByRole('button', { name: 'UsersService.choose (instance) [method]', exact: true })).toHaveCount(0);
  const route = canvas.getByRole('button', { name: 'POST /auth/login [endpoint]', exact: true });
  await route.focus(); await route.press('Enter');
  const scope = page.getByRole('region', { name: 'Module scope diagram' });
  await scope.getByRole('button', { name: 'Details / evidence for POST /auth/login', exact: true }).click();
  const details = page.getByRole('complementary', { name: 'Node details' });
  await expect(details).toBeFocused();
  await expect(details).toContainText('src/auth/auth.controller.ts');
  await expect(details).toContainText('unsupported_call_injected_receiver');
  await details.getByRole('button', { name: 'Copy Context for POST /auth/login', exact: true }).click();
  await expect(details).toContainText('Copied Context for POST /auth/login.');
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain('Declared handler');
  await details.getByRole('button', { name: 'Return to selected scope target' }).click();
  await expect(route).toBeFocused();
  const camera = await canvas.getAttribute('viewBox');
  await page.getByRole('button', { name: 'I/O Flow View', exact: true }).click();
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('UsersService');
  await page.getByRole('list', { name: 'Search results' }).locator(`button[data-result-id="${node('UsersService').id}"]`).click();
  await page.getByRole('button', { name: 'Module Canvas', exact: true }).click();
  await expect(route).toHaveAttribute('aria-pressed', 'true');
  await expect(canvas).toHaveAttribute('viewBox', camera!);
  await breadcrumb.getByRole('button', { name: 'Module: AuthModule', exact: true }).click();
  await expect(canvas.getByRole('button', { name: 'AuthController [controller]', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(canvas.locator('.flow-kind-method')).toHaveCount(0);
  await breadcrumb.getByRole('button', { name: 'System overview', exact: true }).click();
  await expect(breadcrumb.locator('[aria-current="page"]')).toHaveText('System overview');
  expect(errors).toEqual([]); expect(requests).toEqual([]);
});

test('390px shared identity, explicit search relocation, filters, focus and reimport', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/'); await page.locator('#graph-file').setInputFiles(graphPath!);
  const canvas = diagram(page), breadcrumb = page.getByRole('navigation', { name: 'Scope breadcrumb' });
  await page.getByRole('button', { name: /^Shared \/ multiple memberships/ }).click();
  await open(page, 'UsersService', 'service');
  await expect(canvas.getByRole('button', { name: 'UsersService [service]', exact: true })).toHaveCount(1);
  const details = page.getByRole('complementary', { name: 'Node details' });
  await expect(details).toContainText('AuthModule'); await expect(details).toContainText('UsersModule');
  for (const kind of ['static', 'instance']) await expect(canvas.getByRole('button', { name: `UsersService.find (${kind}) [method]`, exact: true })).toHaveCount(1);
  const choose = canvas.getByRole('button', { name: 'UsersService.choose (instance) [method]', exact: true });
  await choose.focus(); await choose.press('Enter');
  await page.getByRole('button', { name: 'Details / evidence for UsersService.choose (instance)', exact: true }).click();
  await expect(details).toBeFocused(); await expect(details).toContainText('unsupported_call_computed_target');
  expect((await details.boundingBox())!.y).toBeLessThan(844);
  await details.getByRole('button', { name: 'Return to selected scope target' }).click(); await expect(choose).toBeFocused();
  await page.getByRole('button', { name: 'Focus neighbors', exact: true }).click();
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('POST /auth/login');
  const result = page.getByRole('list', { name: 'Search results' }).getByRole('button');
  await expect(result).toContainText('Open target scope & go (breadcrumb keeps return scope)'); await result.click();
  await expect(breadcrumb).toContainText('Component: AuthController');
  await expect(breadcrumb).toContainText('Component: UsersService');
  await expect(canvas.locator('.flow-kind-method')).not.toHaveCount(0);
  await page.getByText('Kind filters within scope', { exact: true }).click();
  await page.getByRole('checkbox', { name: 'Endpoint', exact: true }).uncheck();
  await expect(canvas.getByRole('button', { name: 'POST /auth/login [endpoint]', exact: true })).toHaveCount(0);
  await expect(details).toContainText('Select a node');
  await breadcrumb.getByRole('button', { name: 'Component: UsersService', exact: true }).click();
  await expect(choose).toHaveAttribute('aria-pressed', 'true');
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await expect(breadcrumb.locator('[aria-current="page"]')).toHaveText('System overview');
  await expect(canvas.locator('[data-selected="true"]')).toHaveCount(0);
  await expect(page.getByRole('searchbox', { name: 'Search symbols' })).toHaveValue('');
});

test('switching views preserves the saved Flow entry, expansion and selected relation', async ({ page }) => {
  await page.goto('/'); await page.locator('#graph-file').setInputFiles(graphPath!);
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('POST /auth/login');
  await page.getByRole('list', { name: 'Search results' }).getByRole('button').click();
  await page.getByRole('button', { name: 'I/O Flow View', exact: true }).click();
  const flow = page.getByRole('region', { name: 'I/O Flow diagram' });
  await flow.getByRole('combobox').selectOption(node('POST /auth/login').id);
  await flow.getByRole('button', { name: 'AuthService [service]', exact: true }).click();
  await flow.getByRole('button', { name: 'Expand relations of AuthService', exact: true }).click();
  const relation = flow.getByRole('button', { name: 'Relation: AuthService → Requests token → TokenRepository', exact: true });
  await relation.focus(); await relation.press('Enter');
  await expect(relation).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => flow.evaluate(root => {
    const edge = root.querySelector<SVGGElement>('[data-edge-id][aria-pressed="true"]')!;
    const svg = root.querySelector('svg')!.getBoundingClientRect();
    return [edge.dataset.from, edge.dataset.to].every(id => {
      const box = [...root.querySelectorAll<HTMLElement>('[data-node-id]')].find(n => n.dataset.nodeId === id)!.getBoundingClientRect();
      return box.left >= svg.left && box.right <= svg.right && box.top >= svg.top && box.bottom <= svg.bottom;
    });
  })).toBe(true);
  const camera = await flow.locator('svg').getAttribute('viewBox');
  await page.getByRole('button', { name: 'Module Canvas', exact: true }).click();
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('GET /override');
  await page.getByRole('list', { name: 'Search results' }).getByRole('button').click();
  await page.getByRole('button', { name: 'I/O Flow View', exact: true }).click();
  await expect(flow.getByRole('combobox')).toHaveValue(node('POST /auth/login').id);
  await expect(flow.getByRole('button', { name: 'Collapse relations of AuthService', exact: true })).toBeVisible();
  await expect(relation).toHaveAttribute('aria-pressed', 'true');
  const restoredCamera = (await flow.locator('svg').getAttribute('viewBox'))!.split(' ').map(Number);
  camera!.split(' ').map(Number).forEach((value, i) => expect(restoredCamera[i]).toBeCloseTo(value, 8));
});

test('390px breadcrumb restores the saved camera without focus recentering it', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/'); await page.locator('#graph-file').setInputFiles(graphPath!);
  await open(page, 'AuthModule', 'module');
  const canvas = diagram(page), scope = page.getByRole('region', { name: 'Module scope diagram' });
  const controller = canvas.getByRole('button', { name: 'AuthController [controller]', exact: true });
  await controller.focus(); await controller.press('Enter');
  await scope.getByRole('button', { name: 'Zoom out scope', exact: true }).click();
  await canvas.focus(); await canvas.press('ArrowDown');
  const camera = await canvas.getAttribute('viewBox');
  await scope.getByRole('button', { name: 'Open AuthController', exact: true }).click();
  await page.getByRole('navigation', { name: 'Scope breadcrumb' }).getByRole('button', { name: 'Module: AuthModule', exact: true }).click();
  await expect(canvas).toHaveAttribute('viewBox', camera!);
  await expect(controller).toBeFocused();
});

test('cross-Module navigation labels visited scopes separately from actual memberships', async ({ page }) => {
  await page.goto('/'); await page.locator('#graph-file').setInputFiles(graphPath!);
  await open(page, 'AuthModule', 'module');
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('UsersController');
  await page.getByRole('list', { name: 'Search results' }).locator(`button[data-result-id="${node('UsersController').id}"]`).click();
  const breadcrumb = page.getByRole('navigation', { name: 'Scope breadcrumb' });
  await expect(breadcrumb.getByText('Return to visited scopes', { exact: true })).toBeVisible();
  await expect(breadcrumb.locator('[aria-current="page"]')).toHaveText('Component: UsersController');
  await expect(breadcrumb.getByText('Recorded Module memberships: UsersModule', { exact: true })).toBeVisible();
  await expect(breadcrumb).not.toContainText('→');
  await breadcrumb.getByRole('button', { name: 'Module: AuthModule', exact: true }).click();
  await expect(breadcrumb.locator('[aria-current="page"]')).toHaveText('Module: AuthModule');
});

test('pointer selection completes before a scope node is centered', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/'); await page.locator('#graph-file').setInputFiles(graphPath!);
  await page.getByRole('button', { name: /^Shared \/ multiple memberships/ }).click();
  const shared = diagram(page).getByRole('button', { name: 'UsersService [service]', exact: true });
  await shared.click();
  await expect(shared).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('region', { name: 'Module scope diagram' }).getByRole('button', { name: 'Open UsersService', exact: true })).toBeVisible();
});

test('explicit endpoint selection and Details Return stay readable in a dense component', async ({ page }, testInfo) => {
  const dense = JSON.parse(readFileSync(graphPath!, 'utf8')) as SystemGraph;
  const owner = dense.nodes.find(n => n.name === 'AuthController')!;
  const template = dense.nodes.find(n => n.kind === 'method' && n.parentId === owner.id)!;
  const children = Array.from({ length: 40 }, (_, i) => ({ ...template, id: canonicalId('method', owner.id, 'instance', `extra${i}`), name: `extra${i}`, qualifiedName: `${owner.name}.extra${i}` }));
  dense.nodes.push(...children);
  dense.edges.push(...children.map(n => ({ id: canonicalId('edge', owner.id, 'contains', n.id), kind: 'contains' as const, from: owner.id, to: n.id, evidence: n.evidence })));
  const path = testInfo.outputPath('dense-navigation.json'); writeFileSync(path, JSON.stringify(dense));
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto('/'); await page.locator('#graph-file').setInputFiles(path);
  await open(page, 'AuthModule', 'module'); await open(page, 'AuthController', 'controller');
  const scope = page.getByRole('region', { name: 'Module scope diagram' });
  const endpoint = diagram(page).getByRole('button', { name: 'POST /auth/login [endpoint]', exact: true });
  await endpoint.focus(); await endpoint.press('Enter');
  await expect.poll(async () => (await endpoint.boundingBox())!.width).toBeGreaterThanOrEqual(180);
  await scope.getByRole('button', { name: 'Details / evidence for POST /auth/login', exact: true }).click();
  await page.getByRole('button', { name: 'Return to selected scope target', exact: true }).click();
  await expect(endpoint).toBeFocused();
  expect((await endpoint.boundingBox())!.width).toBeGreaterThanOrEqual(180);
  expect((await endpoint.boundingBox())!.height).toBeGreaterThanOrEqual(70);
  expect(await diagram(page).locator('.flow-node').count()).toBeLessThanOrEqual(24);
});

test('390px Details Return keeps the static method name clear of navigation controls', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/'); await page.locator('#graph-file').setInputFiles(graphPath!);
  await page.getByRole('button', { name: /^Shared \/ multiple memberships/ }).click();
  await open(page, 'UsersService', 'service');
  const method = diagram(page).getByRole('button', { name: 'UsersService.find (static) [method]', exact: true });
  await method.focus(); await method.press('Enter');
  await page.getByRole('button', { name: 'Details / evidence for UsersService.find (static)', exact: true }).click();
  await page.getByRole('button', { name: 'Return to selected scope target', exact: true }).click();
  await expect(method).toBeFocused();
  await expect.poll(async () => {
    const controls = await page.getByRole('region', { name: 'Dependency focus controls' }).boundingBox();
    const box = (await method.boundingBox())!;
    return box.y >= Math.max(0, controls!.y + controls!.height) + 4 && box.y + box.height <= 844;
  }).toBe(true);
});

test('embedded sample opens offline, distinguishes duplicate routes and preserves a direct-impact return', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto('/');
  const requests: string[] = [];
  page.on('request', request => requests.push(request.url()));
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await page.getByRole('button', { name: 'Try the NestJS sample' }).press('Enter');
  await expect(page.getByText('Demo · NestJS sample')).toBeVisible();
  await expect(page.locator('.source-access')).toHaveCount(0);
  await expect(diagram(page)).toBeInViewport({ ratio: .9 });
  await page.locator('#symbol-search').fill('GET /users');
  const results = page.locator('button[data-result-id]');
  await expect(results).toHaveCount(2);
  await expect(page.locator('.search-results code').first()).toBeHidden();
  // Playwright's DOM snapshot flattens native summary elements into their group.
  // Check the names that Chromium actually exposes to assistive technology.
  const session = await page.context().newCDPSession(page);
  const { nodes } = await session.send('Accessibility.getFullAXTree');
  await session.detach();
  const ids = nodes.filter(node => !node.ignored && node.role?.value === 'DisclosureTriangle')
    .map(node => node.name?.value);
  expect(ids).toContain('Node ID for GET /users · alias · L10');
  expect(ids).toContain('Node ID for GET /users · list · L7');
  await results.filter({ hasText: 'handler: alias' }).press('Enter');
  await expect(diagram(page).getByRole('button', { name: 'GET /users · alias · L10 [endpoint]', exact: true })).toBeFocused();
  await expect(diagram(page).getByRole('button', { name: 'GET /users · alias · L10 [endpoint]', exact: true })).toBeInViewport();
  await expect(diagram(page).getByRole('button', { name: 'GET /users · list · L7 [endpoint]', exact: true })).toHaveCount(1);
  await page.getByText('Preview Markdown', { exact: true }).click();
  await expect(page.getByLabel('Context preview')).toHaveValue(/## Edge relationship evidence/);
  await page.getByRole('button', { name: 'Direct impact', exact: true }).click();
  await expect(page.locator('.scope-breadcrumb [aria-current]')).toHaveText('Direct impact: GET /users');
  await expect(diagram(page).locator('[data-edge-id]')).toHaveCount(2);
  await page.getByRole('button', { name: 'Component: UsersController', exact: true }).click();
  await expect(page.locator('.scope-breadcrumb [aria-current]')).toHaveText('Component: UsersController');
  await page.locator('#graph-file').setInputFiles({ name: 'broken.json', mimeType: 'application/json', buffer: Buffer.from('{') });
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(diagram(page)).toHaveCount(0);
  expect(requests).toEqual([]);
});
