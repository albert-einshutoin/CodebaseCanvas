import { useEffect, useRef } from 'react';
import { flowIndex } from './flowView';
import { flowNodeName } from './flowGeometry';
import { observationLabel, nodeIdentityDetails, type Diagnostic, type Evidence, type GraphEdge, type GraphNode, type SystemGraph } from './graph';
import { Investigation } from './Investigation';
import { CopyContext } from './CopyContext';
import { SourceLocation } from './SourceInspection';
import { navigationLabel } from './canvasView';
import { relationDescription, type NodeDetailsModel } from './nodeDetails';

export function sourcePosition(value: { file?: string; line?: number; endLine?: number }) {
  if (!value.file) return 'Source location not recorded';
  return `${value.file}${value.line === undefined ? '' : `:${value.line}${value.endLine === undefined ? '' : `–${value.endLine}`}`}`;
}
export function EvidenceList({ items, label, open }: { items: Evidence[]; label: string; open?: boolean }) {
  return <details open={open}><summary>{label} ({items.length})</summary><ul>{items.map((e, i) => <li key={i}>
    <strong>{e.confidence}</strong> — {e.source}<br />{sourcePosition(e)}<SourceLocation value={e} label={`${label} ${i + 1} (${e.source})`} />
  </li>)}</ul></details>;
}
function Diagnostics({ items }: { items: Diagnostic[] }) {
  return items.length ? <ul>{items.map((d, i) => <li key={i}>
    <strong>{d.severity} / {d.code}</strong><p>{d.message}</p>
    <p>{sourcePosition(d)}</p><SourceLocation value={d} label={d.code} />{d.relatedNodeId && <details><summary>Related node ID</summary><code>{d.relatedNodeId}</code></details>}
    {d.skippedCount !== undefined && <p>Skipped call sites: {d.skippedCount}</p>}
  </li>)}</ul> : <p>No diagnostics recorded in this snapshot for this scope.</p>;
}

function Unknowns({ details }: { details: NodeDetailsModel }) {
  const issues = details.diagnostics.concat(details.relatedDiagnostics.flatMap(group => group.diagnostics))
    .filter(d => d.severity !== 'info');
  const file = details.fileDiagnostics.find(d => d.severity !== 'info');
  if (!issues.length && !file) return null;
  return <section className="observations" aria-label="What remains unknown">
    <h3>What remains unknown</h3>
    {issues.slice(0, 2).map((d, i) => <p key={i}>{d.message} <strong>{sourcePosition(d)}</strong>
      {d.skippedCount !== undefined && <> · {d.skippedCount} skipped</>}</p>)}
    {issues.length > 2 && <p>{issues.length - 2} more in Related unknown / diagnostics.</p>}
    {file && <p>Same file, attribution unknown · {file.message} {sourcePosition(file)}</p>}
    <p>A missing edge cannot rule out a dependency. Check the source at the indicated locations.</p>
  </section>;
}

type Props = { details: NodeDetailsModel | undefined; graph: SystemGraph; visibleIds: ReadonlySet<string>; onNavigate: (id: string) => void; onSelectRelation: (id: string) => void; onClose: () => void; viewMode?: 'module' | 'flow'; inspectRequest?: number; onReturn?: () => void; edge?: GraphEdge; copyKey: string };
export function NodeDetails({ details: d, graph, visibleIds, onNavigate, onSelectRelation, onClose, viewMode = 'module', inspectRequest = 0, onReturn, edge, copyKey }: Props) {
  const panel = useRef<HTMLElement>(null);
  const index = flowIndex(graph);
  const { nodes } = index;
  const description = (e: GraphEdge) => relationDescription(e, nodes.get(e.from)!, nodes.get(e.to)!);
  useEffect(() => { if (inspectRequest) panel.current?.focus(); }, [inspectRequest]);
  function target(n: GraphNode) {
    const kind = nodeIdentityDetails(n).methodKind;
    return <><button type="button" onClick={() => onNavigate(n.id)}>
      {navigationLabel(n, visibleIds, viewMode)}: {n.kind === 'endpoint' ? flowNodeName(n, index) : n.name}{kind ? ` (${kind})` : ''} [{n.kind}]
      <small>{sourcePosition(n)}</small>
    </button><details><summary aria-label={`Node ID for ${flowNodeName(n, index)}`}>Node ID</summary><code>{n.id}</code></details></>;
  }
  function targets(nodes: GraphNode[]) {
    return nodes.length ? <ul>{nodes.map(n => <li key={n.id}>{target(n)}</li>)}</ul> : <p>Not recorded in this snapshot.</p>;
  }
  function relations(title: string, rows: NodeDetailsModel['incoming']) {
    const kinds = [...new Set(rows.map(r => r.edge.kind))];
    return <section><h3>{title}</h3>{!rows.length && <p>Not recorded in this snapshot.</p>}{kinds.map(kind =>
      <details key={kind} open><summary>{kind === 'contains' ? 'Registration / ownership' : kind} ({rows.filter(r => r.edge.kind === kind).length})</summary>
        <ul>{rows.filter(r => r.edge.kind === kind).map(r => <li key={r.edge.id} className="relation-row" data-edge-id={r.edge.id}>
          <button type="button" className="relation-select" aria-pressed={edge?.id === r.edge.id} onClick={() => onSelectRelation(r.edge.id)}>Select relation: {description(r.edge)}</button>
          <strong>{r.label}</strong>{target(r.other)}
          <details><summary aria-label={`Canonical edge direction / ID for ${description(r.edge)}`}>Canonical edge direction / ID</summary><p><code>{r.edge.from}</code> → {r.edge.kind} → <code>{r.edge.to}</code></p><p>{r.edge.id}</p></details>
          <EvidenceList items={r.edge.evidence} label={`Edge evidence · ${description(r.edge)}`} />
        </li>)}</ul>
      </details>)}</section>;
  }
  return <aside ref={panel} tabIndex={-1} className="node-details" aria-label="Node details">
    {onReturn && <button type="button" onClick={onReturn}>{viewMode === 'module' ? 'Return to selected scope target' : edge ? 'Return to selected Flow relation' : 'Return to selected Flow node'}</button>}
    {edge && <section className="selected-relation-details" aria-label={viewMode === 'flow' ? 'Selected Flow relation' : 'Selected scope relation'}><h2>Selected relation</h2>
      <p className="relation-description">{description(edge)}</p>
      <CopyContext key={copyKey} graph={graph} target={{ kind: 'edge', id: edge.id }} />
      <EvidenceList items={edge.evidence} label={`Relation evidence · ${description(edge)}`} open />
      <p>Requested tokens and static binding/call facts do not establish runtime implementations or execution.</p>
      {[...new Set([edge.from, edge.to])].map(id => {
        const diagnostics = index.diagnostics.get(id) ?? [];
        return <details key={id}><summary>Endpoint diagnostics · {nodes.get(id)!.qualifiedName ?? nodes.get(id)!.name} ({diagnostics.length} diagnostics)</summary>
          <Diagnostics items={diagnostics} /><p>Zero recorded diagnostics does not imply completeness. Display omissions are separate.</p>
        </details>;
      })}
      <details><summary>Navigate to relation endpoints</summary>{target(nodes.get(edge.from)!)}{edge.from !== edge.to && target(nodes.get(edge.to)!)}</details>
      <details><summary>Canonical relation ID</summary><code>{edge.id}</code></details>
    </section>}
    {!d ? <p>Select a node to inspect its definition, direct relationships and recorded evidence.</p> : <>
      <button type="button" onClick={onClose}>Close details / clear selection</button>
      <CopyContext key={copyKey} graph={graph} target={{ kind: 'node', id: d.node.id }} />
      <h2>{d.node.name}</h2><p>Kind: {d.node.kind}{d.methodKind && ` (${d.methodKind})`}</p>
      {d.node.qualifiedName && <p>{d.node.qualifiedName}</p>}
      <p>{sourcePosition(d.node)}</p><SourceLocation value={d.node} label={`Declaration: ${d.node.name}`} /><details><summary>Canonical node ID</summary><code>{d.node.id}</code></details>
      <Unknowns details={d} />
      <Investigation graph={graph} details={d} />
      {!!d.sites.length && <section className="observations"><h3>Check next · source observations</h3>
        <p>Recorded syntax only. A request does not establish the runtime target.</p>
        <ul>{d.sites.map((site, i) => {
          const owner = nodes.get(site.nodeId)!;
          const position = { file: owner.file, line: site.line };
          const reasons = (index.diagnostics.get(site.nodeId) ?? []).filter(item =>
            item.file === owner.file && item.line === site.line);
          return <li key={i}><strong>{owner.name}</strong> · {observationLabel(site)}
            {reasons.map((r, j) => <p key={j} className="observation-reason">{r.code} · {r.message}</p>)}
            <small>{sourcePosition(position)}</small><SourceLocation value={position} label={`${owner.name} · line ${site.line}`} />
          </li>;
        })}</ul></section>}
      <p>Analyzed at (UTC): <time dateTime={graph.metadata.analyzedAt}>{graph.metadata.analyzedAt}</time></p>
      <p>Analyzer: {graph.metadata.analyzerVersion}</p>
      <p>This is a snapshot. After source changes, re-run analysis and choose the graph file again.</p>
      <EvidenceList items={d.node.evidence} label="Node evidence" />
      <p>confirmed describes a static fact, not runtime behavior. best_effort evidence remains separate.</p>
      {['module', 'controller', 'service', 'repository', 'class'].includes(d.node.kind) && <>
        <h3>Module memberships</h3>{targets(d.memberships)}
        <h3>Direct methods ({d.methods.length})</h3>{targets(d.methods)}
      </>}
      {d.owner && <section><h3>Owning declaration</h3>{target(d.owner)}</section>}
      {d.node.kind === 'endpoint' && <section><h3>Declared endpoint</h3>
        <p>{typeof d.node.metadata?.httpMethod === 'string' ? d.node.metadata.httpMethod : ''} {typeof d.node.metadata?.path === 'string' ? d.node.metadata.path : ''}</p>
        <h4>Controller</h4>{d.controller && target(d.controller)}<h4>Handler</h4>{d.handler && target(d.handler)}
      </section>}
      {d.node.kind === 'database_model' && <section><h3>Model: {d.node.name}</h3><h4>Recorded fields</h4>
        {d.fields.length ? <ul>{d.fields.map((f, i) => <li key={i}>{f.name}{f.type && `: ${f.type}`}</li>)}</ul> : <p>No supported fields recorded in this snapshot.</p>}
      </section>}
      {d.specifier && <section><h3>External symbol</h3><p>Import specifier: {d.specifier}</p><p>Symbol: {d.node.name}</p><p>External identity does not prove a runtime class or resolved implementation.</p></section>}
      <p>Requests token / Requested by describe requested tokens, not resolved implementations or runtime calls.</p>
      {relations('Outgoing relationships', d.outgoing)}{relations('Incoming relationships', d.incoming)}
      <section><h3>Related unknown / diagnostics</h3>
        <h4>Selected node ({d.diagnostics.length} diagnostics)</h4><Diagnostics items={d.diagnostics} />
        {d.relatedDiagnostics.map(group => <details key={group.node.id}><summary>{d.handler ? 'Declared handler' : 'Direct method'}: {group.node.name} ({group.diagnostics.length} diagnostics)</summary>
          {target(group.node)}<Diagnostics items={group.diagnostics} />
        </details>)}
        <p>Selected method scope skipped call sites: {d.skipped} (selected method, direct methods, or declared handler only).</p>
        <details><summary>Same source file notices — not attributed to this node ({d.fileDiagnostics.length})</summary><Diagnostics items={d.fileDiagnostics} /></details>
        <p>Zero recorded diagnostics or skipped sites does not mean complete analysis.</p>
      </section>
      <section><h3>Graph-wide recorded call analysis</h3>
        <p>Scope: {graph.metadata.callAnalysis.scope}; mode: {graph.metadata.callAnalysis.mode}</p>
        <p>Examined: {graph.metadata.callAnalysis.examinedCalls} / emitted: {graph.metadata.callAnalysis.emittedCalls} / skipped: {graph.metadata.callAnalysis.skippedCalls}</p>
        <p>These are graph-wide recorded call sites, not this node's coverage or the number of edges. Per-node examined counts are not recorded.</p>
      </section>
    </>}
  </aside>;
}
