import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';

const origin = 'http://127.0.0.1:4186';
const checkout = join(dirname(fileURLToPath(import.meta.url)), '../../..');
const builtHtml = readFileSync(join(checkout, 'apps/web/dist/index.html'), 'utf8');
const builtAssets = new Set([...builtHtml.matchAll(/(?:src|href)="(\/assets\/[\w.-]+\.(?:js|css))"/g)].map(match => match[1]));
if (builtAssets.size < 2) throw new Error('Current Web build did not declare its JS and CSS assets');
const oracle = JSON.parse(readFileSync(join(checkout, 'examples/nestjs-sample/expected-graph.json'), 'utf8')) as GeneratedGraph;
const graphPath = process.env.CBC_E2E_GRAPH_PATH;
if (!graphPath) throw new Error('CBC_E2E_GRAPH_PATH must name this run\'s CLI output');

const authId = 'class:7372632f617574682f617574682e736572766963652e7473:4175746853657276696365';
const tokenId = 'class:7372632f617574682f746f6b656e2e7265706f7369746f72792e7473:546f6b656e5265706f7369746f7279';
const overrideId = 'class:7372632f72656772657373696f6e732f6f766572726964652e6d6f64756c652e7473:4f76657272696465436f6e74726f6c6c6572';
const usersId = 'class:7372632f75736572732f75736572732e736572766963652e7473:557365727353657276696365';

type GeneratedGraph = {
  schemaVersion: string;
  metadata: { analyzedAt: string; analyzerVersion: string; callAnalysis: { examinedCalls: number; emittedCalls: number; skippedCalls: number } };
  nodes: { id: string; name: string; kind: string; file?: string; parentId?: string }[];
  edges: { id: string; from: string; to: string; kind: string; metadata?: { semantics?: string } }[];
  diagnostics: unknown[];
};

function generated(): GeneratedGraph {
  return JSON.parse(readFileSync(graphPath!, 'utf8')) as GeneratedGraph;
}

async function guardNetwork(page: Page, documentPaths: readonly string[] = ['/']) {
  const rejected: string[] = [];
  await page.route('**/*', async route => {
    const request = route.request();
    const url = new URL(request.url());
    const type = request.resourceType();
    const allowed = request.method() === 'GET' && url.origin === origin && !url.search
      && ((documentPaths.includes(url.pathname) && type === 'document')
        || (builtAssets.has(url.pathname) && type === (url.pathname.endsWith('.js') ? 'script' : 'stylesheet')));
    if (allowed) await route.continue();
    else { rejected.push(`${request.method()} ${request.url()}`); await route.abort(); }
  });
  await page.routeWebSocket('**/*', socket => {
    rejected.push(`WebSocket ${socket.url()}`);
    socket.close();
  });
  return rejected;
}

test('static SPA loads at root and a direct deep path, then reloads without retaining the local graph', async ({ page }) => {
  const rejected = await guardNetwork(page, ['/', '/review']);
  const assetResponses: { url: string; type: string }[] = [];
  page.on('response', response => {
    if (builtAssets.has(new URL(response.url()).pathname)) assetResponses.push({ url: response.url(), type: response.headers()['content-type'] ?? '' });
  });
  const root = await page.goto('/');
  expect(root?.status()).toBe(200);
  expect(root?.headers()['content-type']).toContain('text/html');
  await expect(page.locator('#graph-file')).toBeVisible();
  const deep = await page.goto('/review');
  expect(deep?.status()).toBe(200);
  expect(deep?.headers()['content-type']).toContain('text/html');
  await expect(page.locator('#graph-file')).toBeVisible();
  await page.reload();
  await expect(page.locator('#graph-file')).toBeVisible();
  await importGraph(page);
  await expect(page.getByRole('group', { name: 'Connected static scope graph', exact: true })).toBeVisible();
  await page.reload();
  await expect(page.locator('#graph-file')).toBeVisible();
  await expect(page.getByRole('group', { name: 'Connected static scope graph', exact: true })).toHaveCount(0);
  for (const asset of builtAssets) {
    expect(assetResponses.some(response => new URL(response.url).pathname === asset
      && response.type.includes(asset.endsWith('.js') ? 'javascript' : 'text/css'))).toBe(true);
  }
  expect(rejected).toEqual([]);
});

test('file errors remain visible with the snapshot folded and clear on reimport', async ({ page }) => {
  const rejected = await guardNetwork(page);
  await page.goto('/');
  const graph = generated();
  graph.diagnostics.push({ code: 'TS_PARSE_ERROR', severity: 'error', file: 'broken.ts', message: 'Parse failed' });
  await page.locator('#graph-file').setInputFiles({ name: 'partial.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(graph)) });
  await expect(page.getByRole('alert')).toContainText('Partial analysis · 1');
  await expect(page.locator('.snapshot-disclosure')).toHaveJSProperty('open', false);
  const warning = page.locator('.flow-header .partial:visible');
  await expect(warning).toBeInViewport();
  await page.getByRole('button', { name: 'I/O Flow View', exact: true }).click();
  await expect(warning).toContainText('1 analyzer error');
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await expect(page.getByRole('heading', { name: 'Graph loaded and validated' })).toBeVisible();
  await expect(page.locator('.partial')).toHaveCount(0);
  expect(rejected).toEqual([]);
});

async function importGraph(page: Page, path = graphPath!) {
  await page.locator('#graph-file').setInputFiles(path);
  await expect(page.getByRole('heading', { name: 'Graph loaded and validated' })).toBeVisible();
  await page.locator('.snapshot-disclosure > summary').click();
}

async function selectSearchResult(page: Page, query: string, id: string) {
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill(query);
  await page.getByRole('list', { name: 'Search results' }).locator(`button[data-result-id="${id}"]`).click();
  await expect(page.getByRole('group', { name: 'Connected static scope graph', exact: true }).locator('[data-node-id][data-selected="true"]')).toHaveAttribute('data-node-id', id);
  await expect(page.locator('aside[aria-label="Node details"]')).toContainText(id);
}

test('current CLI graph loads into bounded navigation and supports search, evidence, focus, and real clipboard', async ({ page, context }) => {
  const rejected = await guardNetwork(page);
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin });
  await page.goto('/');
  await importGraph(page);
  const graph = generated();
  expect(graph.schemaVersion).toBe('0.1.1');
  expect(graph.nodes).toHaveLength(57);
  expect(graph.edges).toHaveLength(90);
  expect(graph.diagnostics).toHaveLength(15);
  expect(graph.metadata.callAnalysis).toEqual({ scope: 'parsed_named_class_methods', mode: 'same_class_only', examinedCalls: 9, emittedCalls: 2, skippedCalls: 7 });
  expect(graph.nodes).toEqual(expect.arrayContaining([
    expect.objectContaining({ id: authId, kind: 'service', name: 'AuthService', file: 'src/auth/auth.service.ts' }),
    expect.objectContaining({ id: tokenId, kind: 'repository', name: 'TokenRepository', file: 'src/auth/token.repository.ts' }),
  ]));
  expect(graph.edges).toEqual(expect.arrayContaining([expect.objectContaining({ from: authId, to: tokenId, kind: 'injects', metadata: expect.objectContaining({ semantics: 'requested_token' }) })]));
  const analysis = page.getByRole('region', { name: 'Analysis' });
  await expect(analysis).toContainText('57 nodes · 90 edges · 15 diagnostics');
  await expect(analysis).toContainText('Examined call sites: 9 · Emitted call sites: 2 · Skipped call sites: 7');
  await expect(analysis.locator('time')).toHaveAttribute('datetime', graph.metadata.analyzedAt);
  const canvas = page.getByRole('group', { name: 'Connected static scope graph', exact: true });
  await expect(canvas).toBeVisible();
  await expect(canvas.locator('.flow-node')).toHaveCount(graph.nodes.filter(n => n.kind === 'module').length);
  await selectSearchResult(page, 'AuthService', authId);
  const details = page.locator('aside[aria-label="Node details"]');
  await expect(details.getByRole('heading', { name: 'AuthService' })).toBeVisible();
  await expect(details).toContainText('src/auth/auth.service.ts');
  await expect(details).toContainText(`Analyzed at (UTC): ${graph.metadata.analyzedAt}`);
  await expect(details).toContainText(`Analyzer: ${graph.metadata.analyzerVersion}`);
  await expect(details).toContainText('confirmed describes a static fact, not runtime behavior');
  const token = details.getByRole('listitem').filter({ hasText: 'Requests token' }).filter({ hasText: 'TokenRepository' }).first();
  await expect(token).toBeVisible();
  await token.getByText('Canonical edge direction / ID').click();
  await expect(token).toContainText(authId);
  await expect(token).toContainText(tokenId);
  await token.locator('summary').filter({ hasText: /^Edge evidence/ }).click();
  await expect(token).toContainText('confirmed');
  await expect(details.getByRole('heading', { name: 'Related unknown / diagnostics' })).toBeVisible();
  await details.getByText(/Direct method: login \(1 diagnostics\)/).click();
  await expect(details).toContainText('unsupported_call_injected_receiver');
  await expect(details).toContainText('Skipped call sites: 1');
  await expect(details).toContainText('Examined: 9 / emitted: 2 / skipped: 7');
  const nodesBefore = await canvas.locator('.flow-node').count();
  await page.getByText('Kind filters within scope', { exact: true }).click();
  await page.getByRole('checkbox', { name: 'Database', exact: true }).uncheck();
  const controls = page.getByRole('region', { name: 'Dependency focus controls' });
  await controls.getByRole('button', { name: 'Focus neighbors' }).click();
  await expect(controls).toContainText('Focus: [service] AuthService');
  const card = canvas.locator(`[data-node-id="${authId}"]`);
  await expect(card).toContainText('0 direct diagnostics');
  await expect(card).toContainText('1 skipped call (methods)');
  const ids = await canvas.locator('.flow-node').evaluateAll(nodes => nodes.map(node => node.getAttribute('data-node-id')));
  expect(ids.length).toBeLessThanOrEqual(nodesBefore);
  const incident = graph.edges.filter(e => e.from === authId || e.to === authId);
  const onPage = incident.filter(e => ids.includes(e.from) && ids.includes(e.to));
  const drawn = canvas.locator(`.flow-edge[data-from="${authId}"], .flow-edge[data-to="${authId}"]`);
  await expect(controls).toContainText(`${incident.length} in snapshot · ${onPage.length} between nodes on this page · ${await drawn.count()} drawn`);

  await controls.getByRole('button', { name: 'Clear focus' }).click();
  await expect(page.getByRole('searchbox', { name: 'Search symbols' })).toHaveValue('AuthService');
  await page.evaluate(() => navigator.clipboard.writeText('E2E_SENTINEL'));
  const mcp = details.getByText('Investigate with local MCP', { exact: true });
  await mcp.click();
  await expect(details.getByLabel('Declarations and dependencies')).toHaveValue(JSON.stringify({ focus: authId }));
  await expect(details.getByLabel('Direct dependents')).toHaveValue(JSON.stringify({ focus: authId, view: 'impact' }));
  await mcp.click();
  await details.getByRole('button', { name: 'Copy Context for AuthService' }).click();
  await expect(details).toContainText('Copied Context for AuthService.');
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).not.toBe('E2E_SENTINEL');
  expect(copied).toContain('# CodebaseCanvas Context');
  expect(copied).toContain('AuthService');
  expect(copied).toContain(authId);
  expect(copied).toContain('TokenRepository');
  expect(copied).toContain(graph.metadata.analyzedAt);
  expect(copied).toContain(graph.metadata.analyzerVersion.replaceAll('.', '\\.'));
  expect(copied).toContain('## Coverage at a glance');
  expect(copied).toContain('Graph-wide: parsed_named_class_methods / same_class_only, 7 skipped calls.');
  expect(copied).toContain('Analysis scope / unknown');
  expect(copied).toMatch(/unsupported.*call.*injected.*receiver/);
  expect(copied).toContain('Selected node + included methods: diagnostics=1; skipped call sites=1');
  expect(copied).toContain('confirmed means a stated static fact');
  expect(Array.from(copied).length).toBeLessThanOrEqual(32_000);
  expect(rejected).toEqual([]);
});

test('question search shows local evidence and resets with the graph', async ({ page }) => {
  const rejected = await guardNetwork(page);
  await page.goto('/');
  await importGraph(page);
  const summary = page.getByText('Find symbols in a question');
  await summary.click();
  const input = page.getByLabel('Question or issue text');
  await input.fill('Inspect AuthService and GET /users');
  await page.getByRole('button', { name: 'Find static evidence' }).click();
  const result = page.getByRole('region', { name: 'Question evidence' });
  await expect(result).toContainText('3 exact matches');
  await expect(result).toContainText('Requested token');
  await expect(result).toContainText('TokenRepository');
  await result.getByRole('button', { name: /Inspect AuthService/ }).click();
  await expect(page.getByRole('heading', { name: 'AuthService', exact: true })).toBeVisible();
  await importGraph(page);
  await expect(input).toHaveValue('');
  await expect(result).toHaveCount(0);
  expect(rejected).toEqual([]);
});

test('provider override preserves requested token, unknown receiver, and no inferred runtime implementation', async ({ page, context }) => {
  const rejected = await guardNetwork(page);
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin });
  await page.goto('/');
  await importGraph(page);
  await selectSearchResult(page, 'OverrideController', overrideId);
  const details = page.locator('aside[aria-label="Node details"]');
  await expect(details).toContainText('Requests token / Requested by describe requested tokens, not resolved implementations');
  const requested = details.getByRole('listitem').filter({ hasText: 'Requests token' }).filter({ hasText: 'UsersService' }).first();
  await expect(requested).toContainText(usersId);
  await expect(requested).not.toContainText('MockUsersService');
  await expect(details).toContainText('Related unknown / diagnostics');
  await details.getByText(/Direct method: list \(1 diagnostics\)/).click();
  await expect(details).toContainText('unsupported_call_injected_receiver');
  await details.getByRole('button', { name: 'Copy Context for OverrideController' }).click();
  await expect(details).toContainText('Copied Context for OverrideController.');
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).toContain('OverrideController');
  expect(copied).toContain('UsersService');
  expect(copied).toMatch(/unsupported.*call.*injected.*receiver/);
  expect(copied).toContain('not provider implementations, overrides, instances or runtime calls');
  const graph = generated();
  const mockId = graph.nodes.find(n => n.name === 'MockUsersService')?.id;
  const handler = graph.nodes.find(n => n.name === 'list' && n.file === 'src/regressions/override.module.ts');
  expect(mockId).toBeTruthy();
  expect(handler).toBeTruthy();
  expect(graph.edges.filter(e => e.kind === 'calls' && e.from === handler!.id && e.to === mockId)).toEqual([]);
  const endpointId = oracle.nodes.find(n => n.kind === 'endpoint' && n.name === 'GET /override')?.id;
  expect(endpointId).toBeTruthy();
  await selectSearchResult(page, 'GET /override', endpointId!);
  const endpointDetails = page.locator('aside[aria-label="Node details"]');
  await expect(endpointDetails).toContainText('Handler');
  await expect(endpointDetails).toContainText('list');
  await endpointDetails.getByRole('button', { name: 'Copy Context for GET /override' }).click();
  await expect(endpointDetails).toContainText('Copied Context for GET /override.');
  const endpointContext = await page.evaluate(() => navigator.clipboard.readText());
  expect(endpointContext).toContain('## Endpoint controller requested tokens');
  expect(endpointContext).toContain('UsersService');
  expect(endpointContext).not.toContain('## Endpoint handler static calls');
  expect(endpointContext).toMatch(/unsupported.*call.*injected.*receiver/);
  expect(rejected).toEqual([]);
});

test('unsupported schema and dangling edge are rejected, and a fresh import clears prior state', async ({ page, context }, testInfo) => {
  const rejected = await guardNetwork(page);
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin });
  await page.goto('/');
  const graph = generated();
  const badVersion = testInfo.outputPath('unsupported.json');
  writeFileSync(badVersion, JSON.stringify({ ...graph, schemaVersion: '9.9' }));
  await page.locator('#graph-file').setInputFiles(badVersion);
  await expect(page.getByRole('alert')).toContainText('Unsupported schema version');
  await expect(page.getByRole('group', { name: 'Connected static scope graph', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: /Copy Context/ })).toHaveCount(0);
  await importGraph(page);
  await selectSearchResult(page, 'AuthService', authId);
  await page.getByRole('button', { name: 'Copy Context for AuthService' }).click();
  await expect(page.locator('aside[aria-label="Node details"]')).toContainText('Copied Context for AuthService.');
  const badEdge = testInfo.outputPath('dangling.json');
  writeFileSync(badEdge, JSON.stringify({ ...graph, edges: [{ ...graph.edges[0], to: 'class:00:00' }, ...graph.edges.slice(1)] }));
  await page.locator('#graph-file').setInputFiles(badEdge);
  await expect(page.getByRole('alert')).toContainText('Dangling edge');
  await expect(page.getByRole('group', { name: 'Connected static scope graph', exact: true })).toHaveCount(0);
  await expect(page.locator('aside[aria-label="Node details"]')).toHaveCount(0);
  await expect(page.getByRole('button', { name: /Copy Context/ })).toHaveCount(0);
  await expect(page.getByText('Copied Context for AuthService.')).toHaveCount(0);
  await importGraph(page);
  await expect(page.getByRole('navigation', { name: 'Scope breadcrumb' }).locator('[aria-current="page"]')).toHaveText('System overview');
  await expect(page.getByRole('group', { name: 'Connected static scope graph', exact: true }).locator('[data-selected="true"]')).toHaveCount(0);
  await expect(page.locator('aside[aria-label="Node details"]')).toContainText('Select a node to inspect');
  expect(rejected).toEqual([]);
});

test('network guard detects a forbidden request before it can leave the page', async ({ page }) => {
  const rejected = await guardNetwork(page);
  await page.goto('/');
  await page.evaluate(async () => { try { await fetch('/upload', { method: 'POST', body: 'negative-control' }); } catch { /* blocked by the route */ } });
  await page.evaluate(async path => { try { await fetch(path); } catch { /* asset-shaped fetch is also blocked */ } }, [...builtAssets][0]);
  expect(rejected).toEqual(['POST http://127.0.0.1:4186/upload', `GET ${origin}${[...builtAssets][0]}`]);
});

test('shortcuts reveal skipped calls and catalog search follows a named controller', async ({ page }) => {
  const rejected = await guardNetwork(page);
  await page.goto('/');
  await page.locator('#graph-file').setInputFiles(graphPath!);
  await page.getByRole('button', { name: /^\d+ skipped$/ }).click();
  await expect(page.getByRole('heading', { name: 'Analyzer diagnostics' })).toBeFocused();
  await expect(page.getByLabel('Skipped-call diagnostics only')).toBeChecked();
  const catalog = [
    { file: 'config/routes.rb', line: 2, kind: 'rails_route', name: 'GET /users/:id', target: 'UsersController.show' },
    { file: 'app/controllers/users_controller.rb', line: 3, kind: 'controller_method', name: 'UsersController.show' },
    { file: 'config/routes.rb', line: 4, kind: 'unknown', name: 'Dynamic route' },
  ];
  const graph = generated();
  const files = [...new Set(catalog.map(f => f.file))].map(file => ({ file, sha256: '1'.repeat(64) }));
  const data = { ...graph, schemaVersion: '0.1.2', metadata: { ...graph.metadata, sourceIndex: { files, sites: [], catalog } } };
  await page.locator('#graph-file').setInputFiles({ name: 'catalog.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(data)) });
  await page.getByText(/Declaration catalog · 3 entries/).click();
  await page.getByLabel('Filter declarations').fill('GET /users');
  await page.getByRole('button', { name: 'UsersController.show', exact: true }).click();
  await expect(page.getByText('app/controllers/users_controller.rb:3')).toBeVisible();
  await page.getByLabel('Filter declarations').fill('');
  await page.getByLabel('Unknown only').check();
  await expect(page.locator('.declarations li')).toHaveCount(1);
  await expect(page.locator('.declarations li')).toContainText('Dynamic route');
  expect(rejected).toEqual([]);
});

test('trace follows a column back to its consumer and exposes uncertainty', async ({ page }) => {
  const rejected = await guardNetwork(page);
  await page.goto('/');
  const root = mkdtempSync(join(tmpdir(), 'canvas-trace-'));
  try {
    writeFileSync(join(root, 'schema.prisma'), 'model User {\n id Int @id\n}\n');
    writeFileSync(join(root, 'user.ts'), [
      "import { PrismaClient } from '@prisma/client';",
      "class Users {",
      "  constructor(private db: PrismaClient) {}",
      "  read(id: number, options: object) {",
      "    return this.db.user.findUnique({where: {id, ...options}});",
      "  }",
      "}",
      "class Unverified { constructor(private client: Users) {}",
      "  search() { this.client.user.findUnique({where: {id: 1}}); }",
      "}",
      "class Api { constructor(private users: Users) {}",
      "  get(id: number) { return this.users.read(id, {}); }",
      "}",
    ].join('\n'));
    execFileSync('cargo', ['run', '--locked', '--offline', '--bin', 'codebasecanvas', '--', 'analyze', root, '--trace'], { cwd: checkout });
    await page.locator('#graph-file').setInputFiles(join(root, '.codebasecanvas/graph.json'));
    await expect(page.locator('.trace-panel')).toBeVisible();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
  const panel = page.locator('.trace-panel');
  await panel.getByRole('searchbox').fill('User.id');
  const lookup = panel.locator('li').filter({ hasText: 'findUnique L5 where' });
  await lookup.getByRole('button', { name: 'schema.prisma::User.id', exact: true }).click();
  await panel.getByLabel('Unknown only').check();
  const uncertain = panel.locator('li').filter({ hasText: 'Unverified target schema.prisma::User.id' });
  await expect(uncertain).toContainText('unverified Prisma client origin');
  await expect(uncertain).toContainText('UNKNOWN');
  await expect(uncertain).not.toContainText('→');
  await panel.getByLabel('Unknown only').uncheck();
  await lookup.getByRole('button', { name: 'user.ts::Users.read', exact: true }).click();
  await panel.getByLabel('Direction').selectOption('incoming');
  await expect(panel.getByText('user.ts::Api.get', { exact: true }).first()).toBeVisible();
  await panel.getByLabel('Unknown only').check();
  const gap = panel.locator('li').filter({ hasText: 'spread or computed column' });
  await expect(gap).toContainText('user.ts:5');
  expect(rejected).toEqual([]);
});

test('expands CLI cycle evidence and separates unresolved sites', async ({ page }) => {
  const rejected = await guardNetwork(page);
  await page.goto('/');
  const root = mkdtempSync(join(tmpdir(), 'canvas-cycles-'));
  try {
    writeFileSync(join(root, 'a.ts'), "import {Module,forwardRef} from '@nestjs/common';\nimport {BModule} from './b';\n@Module({imports:[forwardRef(()=>BModule)]}) export class AModule {}");
    writeFileSync(join(root, 'b.ts'), "import {Module} from '@nestjs/common';\nimport {AModule} from './a';\n@Module({imports:[AModule]}) export class BModule {}");
    writeFileSync(join(root, 'app.ts'), "import './a';\nimport './missing';");
    execFileSync('cargo', ['run', '--locked', '--offline', '--bin', 'codebasecanvas', '--', 'analyze', root, '--cycles'], { cwd: checkout });
    await page.locator('#graph-file').setInputFiles(join(root, '.codebasecanvas/graph.json'));
    const panel = page.locator('.cycle-panel');
    await panel.getByText('Dependency cycles', { exact: false }).click();
    await panel.getByRole('combobox', { name: 'Show', exact: true }).selectOption('unknown');
    await expect(panel).toContainText('app.ts:2');
    await expect(panel).toContainText('MissingModule');
    await panel.getByLabel('Dependency layer').selectOption('1');
    await panel.getByRole('searchbox').fill('BModule');
    await panel.getByText('2 members', { exact: false }).click();
    await expect(panel.locator('li').filter({ hasText: 'forwardRef' })).toContainText('a.ts::AModule:3');
    await expect(panel.locator('li').filter({ hasText: 'direct' })).toContainText('b.ts::BModule:3');
    expect(rejected).toEqual([]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
