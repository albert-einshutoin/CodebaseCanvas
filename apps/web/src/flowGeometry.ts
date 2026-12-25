import type { FlowIndex, FlowProjection } from './flowView';
import type { GraphNode } from './graph';
import { nodeIdentityDetails } from './graph';

export const flowNodeSize = { width: 206, height: 88 };
export type Camera = { x: number; y: number; width: number; height: number };
export const flowNodeName = (n: GraphNode, index: FlowIndex) => n.kind === 'method'
  ? `${index.nodes.get(n.parentId!)!.name}.${n.name} (${nodeIdentityDetails(n).methodKind})`
  : n.kind === 'endpoint' && (index.endpointCounts.get(n.name) ?? 0) > 1
    ? `${n.name} · ${index.nodes.get(String(n.metadata!.controllerMethodId))!.name} · L${n.line ?? '?'}` : n.name;

/** Coordinates are presentation only: lane membership and every connector stay canonical. */
export function flowGeometry(view: FlowProjection, relation = false) {
  const columns = relation ? 1 : 3, nodeHeight = relation ? 132 : 88;
  const rowHeight = relation ? 220 : 158, firstRow = relation ? 112 : 98;
  let top = 0;
  const lanes = view.lanes.map(lane => {
    const nodes = lane.nodes.map((node, i) => ({ node, x: 131 + (i % columns) * 280, y: top + firstRow + Math.floor(i / columns) * rowHeight }));
    // Relation cards stack vertically so both names stay readable at 390px.
    const height = relation ? firstRow + Math.max(0, nodes.length - 1) * rowHeight + 128 : 60 + Math.ceil(nodes.length / columns) * rowHeight;
    const result = { ...lane, nodes, x: 0, y: top, width: relation ? 262 : 822, height };
    top += height + 24;
    return result;
  });
  const nodes = lanes.flatMap(l => l.nodes);
  const positions = new Map(nodes.map(n => [n.node.id, n]));
  const edges = view.edges.map(edge => {
    const from = positions.get(edge.from)!, to = positions.get(edge.to)!;
    const siblings = view.edges.filter(e => (e.from === edge.from && e.to === edge.to) || (e.from === edge.to && e.to === edge.from));
    const step = siblings.length > 1 ? Math.min(20, 48 / (siblings.length - 1)) : 0;
    const offset = (siblings.findIndex(e => e.id === edge.id) - (siblings.length - 1) / 2) * step;
    let path: string, label: { x: number; y: number };
    if (from.y === to.y && Math.abs(from.x - to.x) === 280) {
      // Adjacent cards have no intervening node; parallel facts use separate ports.
      const direction = Math.sign(to.x - from.x);
      const x1 = from.x + direction * 103, x2 = to.x - direction * 103;
      path = `M ${x1} ${from.y + offset} H ${x2}`;
      label = { x: (x1 + x2) / 2, y: from.y + offset - 6 };
    } else {
      // Every row uses a clear horizontal band above its cards. The two column
      // gutters stay empty across all lanes, so long edges never traverse a card.
      // Offsets are bounded to 24px inside those bands/gutters, even for many facts.
      const band = relation ? 104 : 80;
      const sourceBand = from.y - band - offset;
      const targetBand = (edge.from === edge.to ? to.y + band : to.y - band) - offset;
      const gutter = (from.x === to.x ? from.x + (from.x < 600 ? 140 : -140) : Math.min(from.x, to.x) + 140) + offset;
      const targetSide = edge.from === edge.to ? to.y + nodeHeight / 2 : to.y - nodeHeight / 2;
      path = `M ${from.x + offset} ${from.y - nodeHeight / 2} V ${sourceBand} H ${gutter} V ${targetBand} H ${to.x + offset} V ${targetSide}`;
      if (from.y === to.y && edge.from !== edge.to) label = { x: (from.x + to.x) / 2, y: sourceBand - 5 };
      else if (to.y < from.y) label = { x: (from.x + offset + gutter) / 2, y: sourceBand - 5 };
      else label = { x: (to.x + offset + gutter) / 2, y: targetBand - 5 };
    }
    return { edge, path, label, from, to };
  });
  return { lanes, nodes, edges, nodeHeight, bounds: { x: -16, y: -16, width: relation ? 294 : 854, height: Math.max(240, top + 8) } };
}
export function fitFlow(bounds: Camera, aspect: number): Camera {
  const width = Math.max(bounds.width, bounds.height * aspect), height = width / aspect;
  return { x: bounds.x - (width - bounds.width) / 2, y: bounds.y - (height - bounds.height) / 2, width, height };
}
export function centerFlow(camera: Camera, x: number, y: number, width = camera.width): Camera {
  const height = width * camera.height / camera.width;
  return { x: x - width / 2, y: y - height / 2, width, height };
}
