import { expect, it } from 'vitest';
import expected from '../../../examples/nestjs-sample/expected-graph.json';
import { canonicalId, SystemGraphSchema } from './graph';
import { directMethods } from './canvasState';
import { projectNavigation } from './navigation';
import { defaultKinds } from './canvasView';
import { flowIndex } from './flowView';

const graph = SystemGraphSchema.parse(expected);
const owners = graph.nodes.filter(n => n.kind === 'controller');
const a = owners[0].id;

it('expands only the explicitly requested owner and retains all canonical visible edges', () => {
  const before = structuredClone(graph);
  for (const owner of graph.nodes.filter(n => directMethods(graph, n.id).length)) {
    const methods = directMethods(graph, owner.id);
    const view = projectNavigation(flowIndex(graph), { scope: { kind: 'component', id: owner.id }, scopePage: 0, enabledKinds: defaultKinds() });
    expect(new Set(view.nodes.filter(n => n.kind === 'method'))).toEqual(new Set(methods));
    expect(view.edges).toEqual(graph.edges.filter(e => view.visibleIds.has(e.from) && view.visibleIds.has(e.to)));
  }
  expect(graph).toEqual(before);
});

it('uses parent and contains identity, not equal method or class names', () => {
  const sameClasses = graph.nodes.filter(n => n.kind === 'class' && n.name === 'Same');
  expect(sameClasses).toHaveLength(2);
  const methods = sameClasses.map(owner => ({
    id: canonicalId('method', owner.id, 'instance', 'sameMethod'), kind: 'method' as const,
    name: 'sameMethod', parentId: owner.id, file: owner.file, line: owner.line, evidence: owner.evidence,
  }));
  const sameNames = SystemGraphSchema.parse({ ...graph, nodes: [...graph.nodes, ...methods], edges: [...graph.edges, ...methods.map(method => ({
    id: canonicalId('edge', method.parentId, 'contains', method.id), kind: 'contains', from: method.parentId, to: method.id, evidence: method.evidence,
  }))] });
  for (const owner of sameClasses) {
    expect(directMethods(sameNames, owner.id).map(n => n.id)).toEqual([canonicalId('method', owner.id, 'instance', 'sameMethod')]);
  }
  const broken = { ...graph, edges: graph.edges.filter(e => !(e.kind === 'contains' && e.from === a)) };
  expect(directMethods(broken, a)).toEqual([]);
  expect(directMethods(graph, graph.nodes.find(n => n.kind === 'interface')!.id)).toEqual([]);
});

it('keeps endpoints in their lexical owner scope without assigning a shared provider a parent', () => {
  const index = flowIndex(graph);
  const endpoint = graph.nodes.find(n => n.kind === 'endpoint')!;
  const view = projectNavigation(index, { scope: { kind: 'component', id: endpoint.parentId! }, scopePage: 0, enabledKinds: defaultKinds() });
  expect(view.nodes).toContain(endpoint);
  expect(view.visibleIds.has(endpoint.parentId!)).toBe(true);
  const shared = graph.nodes.find(n => n.name === 'UsersService')!;
  expect(shared.parentId).toBeUndefined();
  expect(index.memberships.get(shared.id)?.length).toBeGreaterThan(1);
});
