import { flowIndex } from './flowView';
import type { GraphEdge, GraphNode, SystemGraph } from './graph';
import type { NodeDetailsModel } from './nodeDetails';

const line = (n: { file?: string; line?: number; endLine?: number }) =>
  n.file ? `${n.file}${n.line ? ':' + n.line : ''}${n.endLine && n.endLine !== n.line ? '–' + n.endLine : ''}` : 'location unknown';
const evidence = (e: GraphEdge) => e.evidence.slice(0, 3).map(line).join(', ')
  + (e.evidence.length > 3 ? ' …' : '') + (e.evidence.some(v => v.confidence === 'best_effort') ? ' · best effort' : '');
const declaration = (n: GraphNode) => {
  const decorator = n.evidence.find(e => e.source === 'nestjs' && e.file === n.file && e.line);
  return `${n.name} · ${line(n)}${decorator && decorator.line !== n.line ? ' · decorator L' + decorator.line : ''}`;
};

// Only follow explicit module imports and registrations. Names never join two declarations.
export function investigation(graph: SystemGraph, d: NodeDetailsModel) {
  const { adjacent, nodes, observations } = flowIndex(graph);
  const rows: [string, string][] = [];
  let more = false;
  function add(label: string, value: string) {
    if (rows.length < 12) rows.push([label, value]);
    else more = true;
  }
  function registration(e: GraphEdge, label: string) {
    const member = nodes.get(e.to)!;
    const exported = e.metadata?.exportLine;
    add(label, `${member.name} [${member.kind}] · ${evidence(e)}${exported ? ' · exports L' + exported : ''}`);
  }
  function registrations(module: GraphNode, direct: boolean) {
    for (const e of adjacent.get(module.id) ?? []) {
      if (more) break;
      if (e.from === module.id && e.kind === 'contains' && nodes.get(e.to)!.kind !== 'method')
        registration(e, direct ? 'Direct registration' : 'In ' + module.name);
    }
  }
  if (d.controller && d.handler) {
    add('Controller', declaration(d.controller));
    add('Declared route', declaration(d.node));
    add('Handler', declaration(d.handler));
    for (const site of observations.get(d.handler.id) ?? []) {
      if (more) break;
      if (site.detail.kind === 'receiver_call')
        add('Receiver syntax', `this.${site.detail.receiver}.${site.detail.method}(…) · L${site.line} · target unresolved`);
    }
  }
  if (d.node.kind === 'module') registrations(d.node, true);
  for (const { edge, other } of d.outgoing) {
    if (more) break;
    if (edge.kind === 'depends_on' && other.kind === 'module') {
      add('Imports', `${other.name} · ${evidence(edge)}`);
      registrations(other, false);
    }
    if (edge.kind === 'injects') {
      add('Requested token', `${other.name} · ${evidence(edge)}`);
      for (const e of adjacent.get(other.id) ?? []) {
        if (more) break;
        if (e.to === other.id && e.kind === 'contains' && nodes.get(e.from)!.kind === 'module')
          registration(e, 'Registered in ' + nodes.get(e.from)!.name);
      }
    }
  }
  for (const { edge, other } of d.incoming) {
    if (more) break;
    if (edge.kind !== 'contains' || other.kind !== 'module' || d.node.kind === 'method') continue;
    registration(edge, 'Registered in ' + other.name);
    if (d.sites.some(s => s.detail.kind === 'repository_request')) {
      for (const s of observations.get(other.id) ?? []) {
        if (more) break;
        if (s.detail.kind === 'typeorm_feature')
          add('Check forFeature', `${other.file}:${s.line} · ${s.detail.entities.slice(0, 6).join(', ')}${s.detail.entities.length > 6 ? ' …' : ''} · unresolved`);
      }
    }
  }
  for (const site of d.sites) {
    if (more) break;
    if (site.detail.kind === 'repository_request') {
      const reason = d.diagnostics.find(item => item.line === site.line && item.file === d.node.file && item.code === 'unsupported_di_decorator_origin');
      add('Repository request', `@InjectRepository(${site.detail.entity}) · ${line({ file: d.node.file, line: site.line })} · token unresolved${reason ? ' · ' + reason.message : ''}`);
    }
  }
  return { rows, more };
}

export function Investigation({ graph, details }: { graph: SystemGraph; details: NodeDetailsModel }) {
  const { rows, more } = investigation(graph, details);
  if (!rows.length) return null;
  return <section className="investigation" aria-label="Static evidence">
    <h3>Static evidence</h3>
    <p>Recorded declarations only. Runtime injection and execution are unverified.</p>
    <dl>{rows.map(([label, value], i) => <div key={i}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>
    {more && <p>Showing the first 12 entries. Follow the relationships below for more.</p>}
  </section>;
}
