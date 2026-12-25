import { test, expect, type Page } from '@playwright/test';
import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const checkout = resolve(import.meta.dirname, '../../..');
const binary = join(checkout, 'target/debug/codebasecanvas');
const helperBinary = join(checkout, 'target/debug/local-source');

async function start(root: string, port = '0') {
  const child = spawn(helperBinary, ['--root', root, '--assets', join(checkout, 'apps/web/dist'), '--port', port], { stdio: ['ignore', 'pipe', 'pipe'] });
  const url = await new Promise<string>((resolveURL, reject) => {
    let output = '';
    const timer = setTimeout(() => { child.kill(); reject(new Error('helper startup timed out')); }, 10_000);
    child.on('error', error => { clearTimeout(timer); reject(error); });
    child.on('exit', code => { clearTimeout(timer); reject(new Error(`helper exited ${code}`)); });
    child.stdout.on('data', chunk => {
      output += String(chunk);
      const match = /Open (http:\/\/127\.0\.0\.1:\d+\/#local-source=[a-f0-9]+)/.exec(output);
      if (match) { clearTimeout(timer); resolveURL(match[1]); }
    });
  });
  return { child, url };
}
async function stop(child: ChildProcess) {
  await new Promise<void>((resolveExit, reject) => {
    const timer = setTimeout(() => reject(new Error('helper did not stop')), 5000);
    child.once('exit', () => { clearTimeout(timer); resolveExit(); });
    child.kill();
  });
}
async function select(page: Page, name: string) {
  await page.getByRole('searchbox', { name: 'Search symbols' }).fill(name);
  await page.getByRole('list', { name: 'Search results' }).getByRole('button').first().click();
}
async function allow(page: Page) {
  const permission = page.getByRole('region', { name: 'Local source permission' });
  await permission.getByText(/^Local source \/ Cursor/).click();
  await permission.getByRole('button', { name: 'Allow selected local repository' }).click();
  await expect(permission).toContainText('Allowed:');
}

test.beforeAll(() => {
  execFileSync('cargo', ['build', '--locked', '-p', 'codebasecanvas-analyzer', '--bins'], { cwd: checkout });
});

for (const width of [1440, 390]) test(`${width}px local trial survives revoke, stop, restart and explicit CLI reanalysis`, async ({ page: firstPage, context }) => {
  let page = firstPage;
  const root = mkdtempSync(join(tmpdir(), 'canvas trial 日本語 '));
  let helper: ChildProcess | undefined;
  try {
    cpSync(join(checkout, 'examples/nestjs-sample/src'), join(root, 'src'), { recursive: true });
    cpSync(join(checkout, 'examples/nestjs-sample/tsconfig.json'), join(root, 'tsconfig.json'));
    execFileSync(binary, ['analyze', root]);
    const graphPath = join(root, '.codebasecanvas/graph.json');
    const before = readFileSync(graphPath, 'utf8');
    const started = await start(root); helper = started.child;
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await page.setViewportSize({ width, height: width === 390 ? 844 : 900 });
    await page.goto(started.url);
    await page.locator('#graph-file').setInputFiles(graphPath);
    await select(page, 'POST /auth/login');
    let preview = page.getByRole('dialog', { name: 'Local source preview' });
    const inspect = () => page.getByRole('button', { name: 'Preview source · Declaration: POST /auth/login', exact: true }).click();
    await inspect(); await expect(preview).toContainText('permission is absent');
    await preview.getByRole('button', { name: 'Close source preview' }).click();
    await allow(page); await inspect(); await expect(preview).toContainText("@Post('login')");
    await preview.getByRole('button', { name: 'Return to diagram', exact: true }).click();
    await page.getByRole('button', { name: 'Copy Context for POST /auth/login', exact: true }).click();
    await expect(page.getByText('Copied Context for POST /auth/login.', { exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Revoke local source access', exact: true }).click();
    await expect(page.getByRole('region', { name: 'Local source permission' })).toContainText('Permission revoked.');
    await inspect(); await expect(preview).toContainText('permission is absent');
    await preview.getByRole('button', { name: 'Close source preview' }).click();

    await stop(helper); helper = undefined;
    await page.getByRole('button', { name: 'Allow selected local repository' }).click();
    await expect(page.getByRole('region', { name: 'Local source permission' })).toContainText('Local helper is unavailable');
    await expect(page.getByRole('heading', { name: 'Graph loaded and validated' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Copy Context for POST /auth/login', exact: true })).toBeEnabled();

    const restarted = await start(root, new URL(started.url).port); helper = restarted.child;
    expect(restarted.url.split('#')[1]).not.toBe(started.url.split('#')[1]);
    await page.getByRole('button', { name: 'Allow selected local repository' }).click();
    await expect(page.getByRole('region', { name: 'Local source permission' })).toContainText('open the current terminal session URL in a new tab');
    await page.close(); page = await context.newPage();
    preview = page.getByRole('dialog', { name: 'Local source preview' });
    await page.setViewportSize({ width, height: width === 390 ? 844 : 900 });
    await page.goto(restarted.url); await page.locator('#graph-file').setInputFiles(graphPath);
    await allow(page); await select(page, 'POST /auth/login');
    await page.getByRole('button', { name: 'Select relation: POST /auth/login → Declared handler [depends_on] → AuthController.login (instance)', exact: true }).click();
    await page.getByRole('button', { name: 'View this relation with both endpoints', exact: true }).click();
    await page.getByRole('button', { name: /^Copy relation context:/ }).click();
    await expect(page.getByText(/^Copied relation context:/)).toBeVisible();
    const file = join(root, 'src/auth/auth.controller.ts');
    const source = readFileSync(file, 'utf8');
    expect(source).toContain("@Post('login')");
    writeFileSync(file, source.replace("@Post('login')", "@Post('trial-login')"));
    await inspect();
    await expect(preview).toContainText("@Post('trial-login')");
    await expect(preview).toContainText('Source differs from the snapshot');
    await expect(preview.getByRole('button', { name: /^Open in Cursor/ })).toBeDisabled();
    execFileSync(binary, ['analyze', root]);
    const after = JSON.parse(readFileSync(graphPath, 'utf8'));
    expect(after.nodes.some((node: { name: string }) => node.name === 'POST /auth/trial-login')).toBe(true);
    expect(after.nodes.some((node: { name: string }) => node.name === 'POST /auth/login')).toBe(false);
    expect(readFileSync(graphPath, 'utf8')).not.toBe(before);
    await page.locator('#graph-file').setInputFiles(graphPath);
    await expect(preview).not.toBeVisible();
    await expect(page.getByText('Copied Context for POST /auth/login.', { exact: true })).toHaveCount(0);
    await expect(page.getByText(/^Copied relation context:/)).toHaveCount(0);
    await expect(page.getByRole('region', { name: 'Selected relation diagram', exact: true })).toHaveCount(0);
    await expect(page.getByRole('region', { name: 'Selected diagram relation', exact: true })).toHaveCount(0);
    await expect(page.getByRole('region', { name: 'Local source permission' })).toContainText('not authorized');
    await page.getByRole('searchbox', { name: 'Search symbols' }).fill('POST /auth/login');
    await expect(page.getByRole('list', { name: 'Search results' }).getByRole('button')).toHaveCount(0);
    await select(page, 'POST /auth/trial-login');
    await allow(page);
    await page.getByRole('button', { name: 'Preview source · Declaration: POST /auth/trial-login', exact: true }).click();
    await expect(preview).toContainText("@Post('trial-login')");
    await preview.getByRole('button', { name: 'Return to diagram', exact: true }).click();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBe(0);
  } finally {
    if (helper) await stop(helper);
    rmSync(root, { recursive: true, force: true });
  }
});
