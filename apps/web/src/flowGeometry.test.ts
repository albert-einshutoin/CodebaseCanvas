import { expect, it } from 'vitest';
import fixture from '../../../examples/nestjs-sample/expected-graph.json';
import { canonicalId, SystemGraphSchema } from './graph';
import { flowIndex, initialFlowState, projectFlow, projectRelation, transitionFlowState } from './flowView';
import { fitFlow, flowGeometry, flowNodeName } from './flowGeometry';
const graph = SystemGraphSchema.parse(fixture), index = flowIndex(graph);
const id = (name: string) => graph.nodes.find(n => n.name === name)!.id;

it('stacks relation endpoints and gives a self relation one canonical card', () => {
  const edge = graph.edges.find(e => e.kind === 'injects')!;
  const pair = flowGeometry(projectRelation(index, edge.id), true);
  expect(pair.nodes).toHaveLength(2);
  expect(pair.nodes[0].x).toBe(pair.nodes[1].x);
  expect(pair.nodes[0].y + pair.nodeHeight / 2).toBeLessThan(pair.nodes[1].y - pair.nodeHeight / 2);
  expect(pair.edges[0].edge).toBe(edge);
  const owner = graph.nodes.find(n => n.name === 'UsersService')!;
  const self = { id: canonicalId('edge', owner.id, 'imports', owner.id), kind: 'imports' as const, from: owner.id, to: owner.id, evidence: owner.evidence };
  const g = SystemGraphSchema.parse({ ...graph, edges: [...graph.edges, self] });
  const one = flowGeometry(projectRelation(flowIndex(g), self.id), true);
  expect(one.nodes).toHaveLength(1);
  expect(one.edges[0].from).toBe(one.edges[0].to);
  expect(one.edges[0].path).not.toBe('');
});

it('connects only canonical relations with unchanged direction and avoids the middle node on a long handler edge', () => {
  const before = structuredClone(graph);
  const view = projectFlow(index, { ...initialFlowState(1), entryId: id('POST /auth/login') }, null);
  const layout = flowGeometry(view);
  expect(layout.nodes.map(n => n.node.id)).toEqual(view.nodes.map(n => n.id));
  expect(layout.edges.map(e => e.edge)).toEqual(view.edges);
  const handler = layout.edges.find(e => e.edge.from === id('POST /auth/login') && e.edge.kind === 'depends_on')!;
  expect(handler.path).toContain(' H ');
  expect(handler.label.y).toBeLessThan(handler.from.y - 44);
  const camera = fitFlow(layout.bounds, 780 / 420);
  for (const n of layout.nodes) {
    expect(n.x - 103).toBeGreaterThanOrEqual(camera.x);
    expect(n.x + 103).toBeLessThanOrEqual(camera.x + camera.width);
    expect(n.y - 44).toBeGreaterThanOrEqual(camera.y);
    expect(n.y + 44).toBeLessThanOrEqual(camera.y + camera.height);
  }
  expect(graph).toEqual(before);
});

it('lays out shared identities once and preserves static/instance names during expansion', () => {
  const state = transitionFlowState(index, initialFlowState(1), { type: 'expand', id: id('UsersService'), generation: 1 });
  const view = projectFlow(index, state, id('UsersService'));
  const layout = flowGeometry(view);
  expect(layout.nodes.filter(n => n.node.id === id('UsersService'))).toHaveLength(1);
  expect(layout.lanes.find(l => l.key === 'shared')!.nodes.some(n => n.node.id === id('UsersService'))).toBe(true);
  const names = layout.nodes.filter(n => n.node.name === 'find' && n.node.parentId === id('UsersService')).map(n => flowNodeName(n.node, index));
  expect(names).toEqual(expect.arrayContaining(['UsersService.find (static)', 'UsersService.find (instance)']));
});
