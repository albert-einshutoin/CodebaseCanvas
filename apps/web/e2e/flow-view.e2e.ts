import { readFileSync } from 'node:fs';
import { expect, test, type Locator } from '@playwright/test';

const graphPath = process.env.CBC_E2E_GRAPH_PATH;
if (!graphPath) throw new Error('CBC_E2E_GRAPH_PATH must name the current CLI output');
const graph = JSON.parse(readFileSync(graphPath, 'utf8')) as { nodes: { id: string; name: string; kind: string; file: string }[]; edges: { id: string; from: string; to: string; kind: string }[] };
const id = (name: string, file?: string) => graph.nodes.find(n => n.name === name && (!file || n.file === file))!.id;
async function activate(target: Locator) { await target.focus(); await target.press('Enter'); }
async function expectNoNodeCrossings(diagram: Locator) {
  // Sample the actual browser path, independently of the routing implementation.
  const crossings = await diagram.evaluate(svg => {
    const boxes = [...svg.querySelectorAll<SVGForeignObjectElement>('foreignObject[data-node-id]')].map(n => ({
      id: n.dataset.nodeId, x: n.x.baseVal.value + 8, y: n.y.baseVal.value + 8,
      right: n.x.baseVal.value + n.width.baseVal.value - 8, bottom: n.y.baseVal.value + n.height.baseVal.value - 8,
    }));
    return [...svg.querySelectorAll<SVGGElement>('[data-edge-id]')].flatMap(g => {
      const path = g.querySelector<SVGPathElement>('.flow-edge-line')!, length = path.getTotalLength();
      const hits = new Set<string>();
      for (let distance = 0; distance <= length; distance += 2) {
        const p = path.getPointAtLength(distance);
        for (const b of boxes) if (b.id !== g.dataset.from && b.id !== g.dataset.to && p.x > b.x && p.x < b.right && p.y > b.y && p.y < b.bottom) hits.add(b.id!);
      }
      return hits.size ? [{ relation: g.getAttribute('aria-label'), crosses: [...hits] }] : [];
    });
  });
  expect(crossings).toEqual([]);
}

test('CLI file → connected Flow → selected relation evidence/unknown → clipboard → Module → reimport', async ({ page, context, baseURL }) => {
  const errors: string[] = [], requests: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: new URL(baseURL!).origin });
  await page.goto('/');
  page.on('request', r => requests.push(r.url()));
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('POST /auth/login');
  await page.getByRole('list', { name: 'Search results' }).getByRole('button').click();
  await page.getByRole('button', { name: 'Open selected endpoint in Flow', exact: true }).click();
  const flow = page.getByRole('region', { name: 'I/O Flow diagram' });
  const diagram = flow.getByRole('group', { name: 'Connected static Flow graph', exact: true });
  const details = page.getByRole('complementary', { name: 'Node details' });
  await expect(flow).toContainText('Unknown continuation');
  await expect(flow).toContainText('Omitted from this view');
  await expect(diagram.locator('.flow-node')).toHaveCount(5);
  const service = diagram.getByRole('button', { name: 'AuthService [service]', exact: true });
  await activate(service);
  await flow.getByRole('button', { name: 'Expand relations of AuthService', exact: true }).click();
  await expect(diagram).toContainText('TokenRepository');
  await expect(flow.getByRole('button', { name: 'Collapse relations of AuthService', exact: true })).toHaveAttribute('aria-expanded', 'true');
  await activate(diagram.getByRole('button', { name: 'POST /auth/login [endpoint]', exact: true }));
  await activate(service);
  await expect(flow.getByRole('button', { name: 'Collapse relations of AuthService', exact: true })).toBeVisible();
  const selectedRelation = diagram.getByRole('button', { name: 'Relation: AuthService → Requests token → TokenRepository', exact: true });
  await selectedRelation.focus();
  await expect(selectedRelation).toBeFocused();
  await expect(selectedRelation).toHaveCSS('outline-style', 'none');
  await expect(selectedRelation.locator('.flow-edge-line')).toHaveCSS('stroke', 'rgb(29, 78, 216)');
  await selectedRelation.press('Enter');
  await expect(selectedRelation).toHaveAttribute('aria-pressed', 'true');
  const relation = details.getByRole('region', { name: 'Selected Flow relation' });
  await expect(relation).toContainText('src/auth/auth.service.ts:6');
  await relation.locator('summary').filter({ hasText: /^Relation evidence/ }).click();
  await expect(relation).toContainText('confirmed');
  await activate(diagram.getByRole('button', { name: 'AuthController.login (instance) [method]', exact: true }));
  await expect(details).toContainText('unsupported_call_injected_receiver');
  await details.locator('summary').filter({ hasText: /^Node evidence/ }).click();
  await expect(details).toContainText('src/auth/auth.controller.ts');
  await details.getByRole('button', { name: 'Copy Context for login', exact: true }).click();
  await expect(details).toContainText('Copied Context for login.');
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain(String.raw`unsupported\_call\_injected\_receiver`);
  await page.getByRole('button', { name: 'Module Canvas', exact: true }).click();
  await expect(page.getByRole('navigation', { name: 'Scope breadcrumb' })).toContainText('Component: AuthController');
  await expect(page.getByRole('complementary', { name: 'Node details' })).toContainText('POST /auth/login');
  await page.getByRole('button', { name: 'I/O Flow View', exact: true }).click();
  await activate(diagram.getByRole('button', { name: 'AuthService [service]', exact: true }));
  await expect(flow.getByRole('button', { name: 'Collapse relations of AuthService', exact: true })).toBeVisible();
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await expect(page.getByRole('button', { name: 'Module Canvas', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('navigation', { name: 'Scope breadcrumb' }).locator('[aria-current="page"]')).toHaveText('System overview');
  await page.getByRole('button', { name: 'I/O Flow View', exact: true }).click();
  await expect(flow.getByRole('button', { name: /^Collapse relations/ })).toHaveCount(0);
  expect(errors).toEqual([]);
  expect(requests).toEqual([]);
});

test('shared identity, static branch and 390px keyboard Details/Return stay reachable', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/');
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await page.getByRole('button', { name: 'I/O Flow View', exact: true }).click();
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('UsersService');
  await page.getByRole('list', { name: 'Search results' }).getByRole('button').filter({ hasText: id('UsersService') }).click();
  const flow = page.getByRole('region', { name: 'I/O Flow diagram' });
  const diagram = flow.getByRole('group', { name: 'Connected static Flow graph', exact: true });
  const details = page.getByRole('complementary', { name: 'Node details' });
  await expect(details).toContainText('AuthModule'); await expect(details).toContainText('UsersModule');
  await expect(diagram.getByRole('button', { name: 'UsersService [service]', exact: true })).toHaveCount(1);
  await activate(flow.getByRole('button', { name: 'Expand relations of UsersService', exact: true }));
  await expectNoNodeCrossings(diagram);
  for (const kind of ['static', 'instance']) {
    const method = diagram.getByRole('button', { name: `UsersService.find (${kind}) [method]`, exact: true });
    await expect(method).toHaveCount(1); await activate(method);
    await expect(flow.getByRole('button', { name: `Expand relations of UsersService.find (${kind})`, exact: true })).toHaveCount(1);
  }
  await activate(diagram.getByRole('button', { name: 'UsersService.choose (instance) [method]', exact: true }));
  await flow.getByRole('button', { name: 'Expand relations of UsersService.choose (instance)', exact: true }).click();
  await expect(diagram.getByRole('button', { name: 'Relation: UsersService.choose (instance) → calls → UsersService.find (instance)', exact: true })).toHaveCount(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await activate(flow.getByRole('button', { name: 'Details / evidence for UsersService.choose (instance)', exact: true }));
  await expect(details).toBeFocused();
  await expect(details).toContainText('unsupported_call_computed_target');
  expect((await details.boundingBox())!.y).toBeLessThan(844);
  await details.getByRole('button', { name: 'Return to selected Flow node', exact: true }).click();
  await expect(diagram.getByRole('button', { name: 'UsersService.choose (instance) [method]', exact: true })).toBeFocused();
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('AuthService.normalize');
  const result = page.getByRole('list', { name: 'Search results' }).getByRole('button');
  await expect(result).toContainText('Include in Flow & go (selection only)');
  await result.click();
  await expect(diagram.getByRole('button', { name: 'AuthService.normalize (instance) [method]', exact: true })).toHaveCount(1);
  await expect(details).toContainText('normalize');
});

test('connected canonical relations stay inside a bounded diagram after expansion', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto('/');
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill('POST /auth/login');
  await page.getByRole('list', { name: 'Search results' }).getByRole('button').click();
  await page.getByRole('button', { name: 'Open selected endpoint in Flow', exact: true }).click();
  const flow = page.getByRole('region', { name: 'I/O Flow diagram' });
  const diagram = flow.getByRole('group', { name: 'Connected static Flow graph', exact: true });
  await expect(diagram).toBeVisible();
  for (const colorScheme of ['dark', 'light'] as const) {
    await page.emulateMedia({ colorScheme });
    await expect(diagram.locator('.flow-node-button').first()).toHaveCSS('color', 'rgb(15, 23, 42)');
  }
  await expect(diagram.locator('[data-edge-id] path.flow-edge-line')).toHaveCount(9);
  for (const connector of await diagram.locator('[data-edge-id]').all()) {
    const edgeId = await connector.getAttribute('data-edge-id');
    const edge = graph.edges.find(e => e.id === edgeId)!;
    await expect(connector).toHaveAttribute('data-from', edge.from);
    await expect(connector).toHaveAttribute('data-to', edge.to);
    await expect(connector.locator('.flow-edge-line')).toHaveAttribute('marker-end', `url(#flow-arrow-${edge.kind})`);
  }
  await activate(diagram.getByRole('button', { name: 'AuthController [controller]', exact: true }));
  await flow.getByRole('button', { name: 'Expand relations of AuthController', exact: true }).click();
  await expectNoNodeCrossings(diagram);
  expect((await diagram.boundingBox())!.height).toBeLessThan(500);
  expect((await flow.boundingBox())!.height).toBeLessThan(1000);
  await expect(flow.getByText('Text alternative · nodes and canonical directed relations', { exact: true })).toBeVisible();
  const before = await diagram.getAttribute('viewBox');
  await flow.getByRole('button', { name: 'Zoom in Flow', exact: true }).click();
  await expect(diagram).not.toHaveAttribute('viewBox', before!);
  await flow.getByRole('button', { name: 'Fit Flow', exact: true }).click();
});
