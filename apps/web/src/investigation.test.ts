import { expect, it } from 'vitest';
import fixture from '../../../examples/nestjs-sample/expected-graph.json';
import { SystemGraphSchema } from './graph';
import { generateContextMarkdown, generateRelationContextMarkdown } from './contextMarkdown';
import { investigation } from './Investigation';
import { nodeDetails } from './nodeDetails';
import { mentions } from './TaskLookup';

const graph = SystemGraphSchema.parse(fixture);
const find = (name: string) => graph.nodes.find(n => n.name === name)!;

it('looks up literal mentions without guessing a route or merging duplicates', () => {
  const matches = mentions(graph, 'AuthService and 「GET /users」 and AuthService');
  expect(matches.map(n => n.name).sort()).toEqual(['AuthService', 'GET /users', 'GET /users']);
  expect(mentions(graph, '"GET /users",AuthService')).toEqual(matches);
  expect(mentions(graph, 'AuthServiceとUsersServiceの依存は？').map(n => n.name).sort()).toEqual(['AuthService', 'UsersService']);
  expect(mentions(graph, 'GET /usersの処理は？')).toHaveLength(2);
  expect(mentions(graph, 'GET /usersとPOST /auth/loginの処理は？')).toHaveLength(3);
  expect(mentions(graph, '顧客AuthServiceの依存')).toEqual([]);
  expect(mentions(graph, '「AuthServiceの補助」「GET /usersの詳細」')).toEqual([]);
  expect(mentions(graph, '「 GET /usersの詳細」')).toEqual([]);
  expect(mentions(graph, '「 GET /users 」')).toHaveLength(2);
  expect(mentions(graph, '「 GET /users」')).toHaveLength(2);
  expect(mentions(graph, 'FakeAuthService GET /users/missing')).toEqual([]);
});

it('does not shorten a route at punctuation and select another endpoint', () => {
  const paths = ['GET /files/a', 'GET /files/a,b', 'GET /files/a;b'];
  const routes = { ...graph, nodes: paths.map(name => ({ ...find('GET /users'), name })) };
  for (const name of paths.slice(1)) {
    for (const text of [name, `Inspect "${name}"`]) {
      expect(mentions(routes, text).map(n => n.name)).toEqual([name]);
    }
  }
});

it('keeps imports, direct registrations and method ownership distinct', () => {
  const rows = (name: string) => investigation(graph, nodeDetails(graph, find(name).id)!).rows;
  expect(rows('DynamicFeature')).toEqual([]);
  expect(rows('AppModule')).toContainEqual(['In UsersModule', expect.stringContaining('UsersService')]);
  expect(rows('AppModule').some(([k]) => k === 'Direct registration')).toBe(false);
  expect(rows('UsersModule')).toContainEqual(['Direct registration', expect.stringContaining('UsersService')]);
});

it('only accepts positive export lines on module registrations', () => {
  const changed = structuredClone(graph);
  const member = changed.edges.find(e => e.from === find('UsersModule').id && e.to === find('UsersService').id)!;
  member.metadata = { exportLine: 5 };
  expect(SystemGraphSchema.safeParse(changed).success).toBe(true);
  const details = nodeDetails(changed, find('UsersModule').id)!;
  expect(investigation(changed, details).rows).toContainEqual(['Direct registration', expect.stringContaining('exports L5')]);
  expect(generateContextMarkdown(changed, member.from).markdown).toMatch(/exports in N\d+ file at line=5/);
  expect(generateRelationContextMarkdown(changed, member.id).markdown).toMatch(/exports in N\d+ file at line=5/);
  member.metadata = { exportLine: 0 };
  expect(SystemGraphSchema.safeParse(changed).success).toBe(false);
  member.metadata = { exportLine: 5 };
  changed.edges.find(e => e.kind === 'injects')!.metadata!.exportLine = 1;
  expect(SystemGraphSchema.safeParse(changed).success).toBe(false);
});
