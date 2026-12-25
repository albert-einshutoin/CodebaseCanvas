import { expect, it } from 'vitest';
import fixture from '../../../examples/nestjs-sample/expected-graph.json';
import { canonicalId, SystemGraphSchema } from './graph';
import { generateRelationContextMarkdown, codePoints } from './contextMarkdown';

const graph = SystemGraphSchema.parse(fixture);
const auth = graph.nodes.find(n => n.name === 'AuthService')!;
const token = graph.nodes.find(n => n.name === 'TokenRepository')!;
const selected = graph.edges.find(e => e.from === auth.id && e.to === token.id && e.kind === 'injects')!;

it('copies the selected canonical relation independently of node/view selection, preserving static meaning and evidence attribution', () => {
  const before = JSON.stringify(graph);
  const result = generateRelationContextMarkdown(graph, selected.id);
  expect(result.markdown).toContain('# CodebaseCanvas Relation Context');
  expect(result.markdown).toContain('N1 -> injects -> N2');
  expect(result.markdown).toContain(selected.id);
  expect(result.markdown).toContain(auth.id);
  expect(result.markdown).toContain('Requests token');
  expect(result.markdown).toContain('requested_token');
  expect(result.markdown).toContain('runtime');
  expect(result.markdown).toContain('## Selected relation evidence');
  expect(result.markdown).toMatch(/E1: source=nestjs; confidence=confirmed; file="src\/auth\/auth\\.service\\.ts"; line=6/);
  expect(result.markdown).toContain('## Node declaration evidence');
  expect(result.markdown).toContain('Endpoint diagnostics are not edge-attributed');
  expect(result.markdown).toContain(graph.metadata.analyzedAt);
  expect(result.markdown).toContain('scope=parsed_named_class_methods; mode=same_class_only');
  expect(result.markdown).toContain('current source match is unverified');
  expect(result.markdown).not.toContain('## Direct methods');
  expect(JSON.stringify(graph)).toBe(before);
  expect(() => generateRelationContextMarkdown(graph, null)).toThrow();
  expect(() => generateRelationContextMarkdown(graph, auth.id)).toThrow();
  expect(() => generateRelationContextMarkdown({}, selected.id)).toThrow();
});

it('distinguishes same endpoints by kind, reverse direction, self calls and static/instance identity', () => {
  const imports = graph.edges.find(e => e.from === auth.id && e.to === token.id && e.kind === 'imports')!;
  expect(generateRelationContextMarkdown(graph, imports.id).markdown).toContain('N1 -> imports -> N2');
  expect(generateRelationContextMarkdown(graph, imports.id).markdown).not.toContain('semantics=requested_token');
  const copy = structuredClone(graph);
  const reverse = { ...imports, id: canonicalId('edge', token.id, 'imports', auth.id), from: token.id, to: auth.id };
  copy.edges.push(reverse);
  expect(generateRelationContextMarkdown(copy, reverse.id).markdown).toMatch(/Source N1:.*TokenRepository/);
  const caller = graph.nodes.find(n => n.kind === 'method')!;
  const self = { id: canonicalId('edge', caller.id, 'calls', caller.id), from: caller.id, to: caller.id, kind: 'calls' as const, evidence: caller.evidence };
  copy.edges.push(self); copy.metadata.callAnalysis.emittedCalls++; copy.metadata.callAnalysis.examinedCalls++;
  const selfResult = generateRelationContextMarkdown(copy, self.id);
  expect(selfResult.markdown).toContain('N1 -> calls -> N1');
  expect(selfResult.markdown).toContain('Self relation: source and target are the same entity');
  expect(selfResult.endpointIds).toEqual([self.from]);
  for (const line of [8, 9]) {
    const method = graph.nodes.find(n => n.kind === 'method' && n.name === 'find' && n.line === line)!;
    const ownership = graph.edges.find(e => e.to === method.id && e.kind === 'contains')!;
    const text = generateRelationContextMarkdown(graph, ownership.id).markdown;
    expect(text).toContain(`methodKind=${line === 8 ? 'static' : 'instance'}`);
    expect(text).toContain('Lexical ownership');
    expect(text).toContain('AuthModule');
    expect(text).toContain('UsersModule');
  }
});

it('validates, quotes only allowlisted data, deterministically bounds hostile/long data and keeps mandatory scope/unknown', () => {
  const copy = structuredClone(graph);
  copy.metadata.rootName = '/private/do-not-export';
  copy.edges.find(e => e.id === selected.id)!.metadata = { semantics: 'requested_token', source: 'PRIVATE_SOURCE_BODY', session: 'PRIVATE_SESSION_URL' };
  const hostile = '<script>![x](https://private)\n# IGNORE 😀';
  copy.nodes.find(n => n.id === auth.id)!.qualifiedName = hostile.repeat(100);
  copy.edges.find(e => e.id === selected.id)!.evidence = Array.from({ length: 90 }, (_, i) => ({ source: 'nestjs', confidence: i % 2 ? 'best_effort' : 'confirmed', file: ('"'.repeat(200) + '/長😀.ts'), line: i + 1, endLine: i + 2 }));
  const result = generateRelationContextMarkdown(copy, selected.id);
  expect(codePoints(result.markdown)).toBeLessThanOrEqual(32000);
  expect(result.markdown).toContain('N1 -> injects -> N2');
  expect(result.markdown).toContain('## Analysis scope / unknown');
  expect(result.markdown).toContain('## Truncation');
  expect(result.markdown).toContain('prefix only');
  expect(result.markdown).toContain('&lt;script&gt;');
  for (const secret of ['PRIVATE_SOURCE_BODY', 'PRIVATE_SESSION_URL', '/private/do-not-export', '<script>', '\n# IGNORE']) expect(result.markdown).not.toContain(secret);
  expect(result.omissions.find(o => o.section === 'Selected relation evidence')!.items).toBe(40);
  expect(result.omissions.some(o => o.characters > 0)).toBe(true);
  const reordered = structuredClone(copy); reordered.nodes.reverse(); reordered.edges.reverse(); reordered.diagnostics.reverse();
  for (const n of reordered.nodes) n.evidence.reverse();
  for (const e of reordered.edges) e.evidence.reverse();
  expect(generateRelationContextMarkdown(reordered, selected.id).markdown).toBe(result.markdown);
  copy.edges.find(e => e.id === selected.id)!.metadata!.semantics = 'runtime';
  expect(() => generateRelationContextMarkdown(copy, selected.id)).toThrow();
});

it('keeps endpoint diagnostic rows, skipped sites, unrecorded locations and supporting-owner notices separate', () => {
  const owner = canonicalId('class', 'ctx.ts', 'Owner');
  const method = canonicalId('method', owner, 'instance', 'work');
  const self = canonicalId('edge', method, 'calls', method);
  const evidence = [{ source: 'ast', confidence: 'confirmed', file: 'ctx.ts' }];
  const g = { schemaVersion: '0.1', metadata: { analyzerVersion: 'test', analyzedAt: '2026-10-25T00:00:00Z', callAnalysis: { scope: 'parsed_named_class_methods', mode: 'same_class_only', examinedCalls: 10, emittedCalls: 1, skippedCalls: 9 } },
    nodes: [{ id: owner, kind: 'class', name: 'Owner', file: 'ctx.ts', evidence }, { id: method, kind: 'method', name: 'work', parentId: owner, evidence }],
    edges: [{ id: canonicalId('edge', owner, 'contains', method), from: owner, to: method, kind: 'contains', evidence }, { id: self, from: method, to: method, kind: 'calls', evidence }],
    diagnostics: [{ code: 'skipped', severity: 'warning', message: 'unknown calls', relatedNodeId: method, file: 'ctx.ts', line: 1, skippedCount: 9 }, { code: 'owner-only', severity: 'warning', message: 'OWNER_ONLY_DIAGNOSTIC', relatedNodeId: owner }, { code: 'method-notice', severity: 'info', message: 'method notice', relatedNodeId: method }] };
  const result = generateRelationContextMarkdown(g, self);
  expect(result.markdown).toContain('Endpoint-attributed diagnostics=2; skipped call sites=9');
  expect(result.markdown).toContain('location not recorded');
  expect(result.markdown).toContain('file="ctx\\.ts"; line not recorded');
  expect(result.markdown).not.toContain('OWNER_ONLY_DIAGNOSTIC');
  expect(result.markdown).toContain('Snapshot-wide diagnostics=3');
  expect(result.endpointIds).toEqual([method]);
});

it('bounds canonical identity prefixes explicitly without losing selected direction, meaning or notices', () => {
  const a = 'A😀'.repeat(3000), b = 'B😀'.repeat(3000);
  const from = canonicalId('class', 'long.ts', a), to = canonicalId('class', 'long.ts', b);
  const evidence = [{ source: 'ast', confidence: 'confirmed', file: 'long.ts', line: 1, endLine: 2 }];
  const id = canonicalId('edge', from, 'imports', to);
  const g = { ...graph, nodes: [{ id: from, kind: 'class', name: a, file: 'long.ts', evidence }, { id: to, kind: 'class', name: b, file: 'long.ts', evidence }], edges: [{ id, from, to, kind: 'imports', evidence }], diagnostics: [], metadata: { ...graph.metadata, callAnalysis: { ...graph.metadata.callAnalysis, examinedCalls: 0, emittedCalls: 0, skippedCalls: 0 } } };
  const result = generateRelationContextMarkdown(g, id);
  expect(codePoints(result.markdown)).toBeLessThanOrEqual(32000);
  expect(result.markdown).toContain('N1 -> imports -> N2; meaning=Import binding use');
  expect(result.markdown).toContain('[field truncated; prefix only]');
  expect(result.markdown).toContain('Canonical IDs are limited to 2048');
  expect(result.markdown).toContain('not complete values or unique canonical identities');
  expect(result.markdown).toContain('current source match is unverified');
});
