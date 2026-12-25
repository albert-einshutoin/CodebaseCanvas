import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { GraphEdge, GraphNode } from './graph';
import type { FlowAction, FlowIndex, FlowProjection, FlowState } from './flowView';
import { relationDescription, relationshipLabel } from './nodeDetails';
import { centerFlow, fitFlow, flowGeometry, flowNodeName, type Camera } from './flowGeometry';
import { benchmarkEnabled, benchmarkMark } from './benchmarkTiming';
import type { CanvasState } from './canvasState';

const colors: Record<GraphEdge['kind'], string> = { exposes: '#9d174d', depends_on: '#7e22ce', injects: '#0369a1', calls: '#166534', contains: '#475569', imports: '#64748b', reads: '#475569', writes: '#475569' };
const edgeCaption = (edge: GraphEdge, from: GraphNode) => edge.kind === 'injects' ? 'Requests token' : edge.kind === 'depends_on' ? from.kind === 'endpoint' ? 'Declared handler' : 'Module import' : edge.kind;
export type DiagramReturnRequest = { kind: 'node' | 'edge'; id: string; sequence: number; focusEntry?: boolean };
type Props = { index: FlowIndex; view: FlowProjection; state: FlowState; selectedId: string | null; selectedEdgeId: string | null;
  onSelectEdge: (id: string | null) => void; onInspectRelation: () => void; onOpenRelation: () => void;
  onNavigate: (id: string) => void; onInspect: (id: string) => void; onChange: (action: FlowAction) => void;
  returnRequest?: DiagramReturnRequest | null;
  relation?: { origin: 'Module' | 'Flow'; onBack: () => void };
  navigation?: { title: string; breadcrumb: ReactNode; cameraKey: string; focusRequest: CanvasState['focusRequest']; focusIds?: ReadonlySet<string> | null; focusEdgeIds?: ReadonlySet<string>; onOpen: (id: string) => void; canOpen: (id: string) => boolean } };
export function FlowView({ index, view, state, selectedId, selectedEdgeId, onSelectEdge, onInspectRelation, onOpenRelation, onNavigate, onInspect, onChange, navigation, returnRequest, relation }: Props) {
  const root = useRef<HTMLElement>(null), viewport = useRef<SVGSVGElement>(null);
  const relationMode = !!relation;
  const measureScope = !!navigation && benchmarkEnabled(state.generation);
  const layout = useMemo(() => {
    if (measureScope) benchmarkMark(state.generation, 'layout_start');
    const geometry = flowGeometry(view, relationMode);
    if (measureScope) benchmarkMark(state.generation, 'layout_end');
    return geometry;
  }, [view, relationMode, measureScope, state.generation]);
  const latestLayout = useRef(layout);
  latestLayout.current = layout;
  const [camera, setCamera] = useState<Camera>(() => fitFlow(layout.bounds, 1.8));
  const size = useRef({ width: 800, height: 440 });
  const drag = useRef<{ x: number; y: number; camera: Camera } | null>(null);
  const previousSelected = useRef(selectedId);
  const cameras = useRef(new Map<string, Camera>());
  const cameraRef = useRef(camera);
  cameraRef.current = camera;
  const cameraKey = navigation?.cameraKey;
  const restoringFocus = useRef(false);
  const pointerFocusing = useRef(false);
  const pendingReturn = useRef<number | null>(null), completedReturn = useRef<number | null>(null);
  const prefix = relation ? 'relation' : navigation ? 'module' : 'flow';
  const pointerHandlers = {
    onPointerDown: () => { pointerFocusing.current = true; },
    onPointerUp: () => { pointerFocusing.current = false; },
    onPointerCancel: () => { pointerFocusing.current = false; },
  };
  const name = (n: GraphNode) => flowNodeName(n, index);
  const counts = (n: GraphNode) => {
    const direct = index.diagnostics.get(n.id)?.length ?? 0;
    const omitted = view.omittedByNode.get(n.id) ?? 0;
    const skipped = index.skippedCalls.get(n.id);
    return { summary: `${direct} direct diagnostics · ${omitted} omitted`,
      skipped: skipped ? `${skipped} skipped call${skipped === 1 ? '' : 's'} (${n.kind === 'endpoint' ? 'handler' : n.kind === 'method' ? 'here' : 'methods'})` : '' };
  };
  const selected = index.nodes.get(selectedId ?? '');
  const selectedEdge = index.edges.get(selectedEdgeId ?? '');
  const drawnEdge = view.edges.some(e => e.id === selectedEdgeId);
  const strong = new Set<string>();
  if (selectedEdge) { strong.add(selectedEdge.from); strong.add(selectedEdge.to); }
  else if (selectedId) {
    strong.add(selectedId);
    for (const e of view.edges) if (e.from === selectedId || e.to === selectedId) { strong.add(e.from); strong.add(e.to); }
  }
  useEffect(() => { if (!relation) root.current?.scrollIntoView({ block: 'start' }); }, []);
  useEffect(() => {
    if (!cameraKey) return;
    previousSelected.current = selectedId;
    setCamera(cameras.current.get(cameraKey) ?? fitFlow(layout.bounds, size.current.width / size.current.height));
    root.current?.querySelector('h2')?.focus();
    return () => { cameras.current.set(cameraKey, cameraRef.current); };
  }, [cameraKey]);
  useEffect(() => {
    const id = navigation?.focusRequest?.id;
    if (id) {
      // Back restores a camera and a focus target independently; focus must not
      // override the saved viewport, including the narrow-screen centering rule.
      restoringFocus.current = !!navigation?.focusRequest?.restoreViewport;
      document.getElementById(`module-node-${id}`)?.focus({ preventScroll: true });
      restoringFocus.current = false;
    }
  }, [navigation?.focusRequest]);
  const initialFit = useRef<Camera | null>(null);
  useLayoutEffect(() => {
    // Start only after React has committed the fitted camera to the Module SVG.
    if (!measureScope || initialFit.current !== camera) return;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => benchmarkMark(state.generation, 'render_end'));
    });
    return () => cancelAnimationFrame(frame);
  }, [camera, measureScope, state.generation]);
  useEffect(() => {
    const svg = viewport.current;
    if (!svg) return;
    let first = true;
    const observer = new ResizeObserver(() => {
      const bounds = svg.getBoundingClientRect();
      if (!bounds.width || !bounds.height) return;
      size.current = bounds;
      // Only the temporary relation view refits on resize; exploration keeps its camera.
      if (first || relationMode) {
        const fitted = fitFlow(latestLayout.current.bounds, bounds.width / bounds.height);
        if (measureScope) initialFit.current = fitted;
        setCamera(fitted);
        first = false;
      } else setCamera(c => ({ ...c, height: c.width * bounds.height / bounds.width }));
    });
    observer.observe(svg);
    return () => observer.disconnect();
  }, []);
  function center(x: number, y: number) {
    setCamera(c => centerFlow(c, x, y, Math.min(c.width, Math.max(320, size.current.width))));
  }
  // Node Return owns two commits: first focus/center, then measure that camera's DOM.
  // Pointer activation, keyboard focus and Back never enter this scroll path.
  useLayoutEffect(() => {
    if (!returnRequest) { pendingReturn.current = null; return; }
    const { kind, id, sequence } = returnRequest;
    if (completedReturn.current === sequence) return;
    if (kind === 'edge') {
      // A relation can be outside this bounded page. Return to its canonical
      // summary without adding endpoints or changing the user's camera.
      const summary = document.getElementById(`${prefix}-relation-${id}`);
      const target = relation ? viewport.current : returnRequest.focusEntry ? summary?.querySelector<HTMLButtonElement>('.open-relation') : summary;
      if (!target) return;
      completedReturn.current = sequence;
      target.focus({ preventScroll: true });
      const controls = document.querySelector('.neighborhood-controls');
      const top = controls && getComputedStyle(controls).position === 'sticky' ? Math.max(0, controls.getBoundingClientRect().bottom) : 0;
      const box = target.getBoundingClientRect();
      if (box.top < top + 8 || box.bottom > innerHeight - 8) window.scrollBy({ top: box.top - top - 8 });
      return;
    }
    const position = layout.nodes.find(n => n.node.id === id);
    const target = document.getElementById(`${prefix}-${kind}-${id}`);
    if (!position || !target) return;
    if (pendingReturn.current !== sequence) {
      pendingReturn.current = sequence;
      restoringFocus.current = true;
      target.focus({ preventScroll: true });
      restoringFocus.current = false;
      center(position.x, position.y);
      return;
    }
    completedReturn.current = sequence;
    pendingReturn.current = null;
    if (document.activeElement !== target) return;
    const controls = document.querySelector('.neighborhood-controls');
    const top = controls && getComputedStyle(controls).position === 'sticky' ? Math.max(0, controls.getBoundingClientRect().bottom) : 0;
    const box = (target.querySelector('.flow-edge-label') ?? target).getBoundingClientRect();
    if (box.top < top + 8 || box.bottom > innerHeight - 8) window.scrollBy({ top: box.top - (top + (innerHeight - top - box.height) / 2) });
  }, [returnRequest, camera, layout, prefix]);
  useEffect(() => {
    if (previousSelected.current === selectedId) return;
    previousSelected.current = selectedId;
    const target = layout.nodes.find(n => n.node.id === selectedId);
    if (!navigation && target?.node.kind === 'endpoint' && !state.expandedIds.size) setCamera(fitFlow(layout.bounds, size.current.width / size.current.height));
    else if (target) center(target.x, target.y);
  }, [selectedId, layout]);
  useEffect(() => {
    const relation = layout.edges.find(e => e.edge.id === selectedEdgeId);
    if (!relation) return;
    const { from, to } = relation;
    setCamera(fitFlow({ x: Math.min(from.x, to.x) - 170, y: Math.min(from.y, to.y) - 110,
      width: Math.abs(from.x - to.x) + 340, height: Math.abs(from.y - to.y) + 220 }, size.current.width / size.current.height));
  }, [selectedEdgeId, layout]);
  function zoom(factor: number) { setCamera(c => centerFlow(c, c.x + c.width / 2, c.y + c.height / 2, Math.min(5000, Math.max(240, c.width * factor)))); }
  function fit() { setCamera(fitFlow(layout.bounds, size.current.width / size.current.height)); }
  function selectNode(id: string) { onSelectEdge(null); onNavigate(id); }
  function target(n: GraphNode) { return <button type="button" onClick={() => selectNode(n.id)}>{name(n)} <small>[{n.kind}]</small></button>; }
  return <section ref={root} className={`flow-shell${relation ? ' relation-diagram' : ''}`} aria-label={relation ? 'Selected relation diagram' : navigation ? 'Module scope diagram' : 'I/O Flow diagram'} data-flow-nodes={view.nodes.length} data-flow-edges={view.edges.length}>
    {navigation?.breadcrumb}
    <header className="flow-header"><h2 tabIndex={-1}>{relation ? 'Selected relation diagram' : navigation?.title ?? 'I/O Flow View'}</h2><p className="flow-static-notice">Static relations · placement is not execution order.</p>
      {index.errorCount > 0 && <p className="partial"><strong>Partial analysis · {index.errorCount} analyzer error{index.errorCount === 1 ? '' : 's'}.</strong> Nodes and relations may be missing. Review Snapshot analysis above.</p>}
      {!navigation && !relation && <><label>HTTP entry <select value={view.entry?.kind === 'endpoint' ? view.entry.id : ''} onChange={e => {
        onChange({ type: 'entry', id: e.currentTarget.value, generation: state.generation }); onNavigate(e.currentTarget.value);
      }}><option value="" disabled>Choose a declared route</option>{index.entries.map(n => <option key={n.id} value={n.id}>{n.name} · {index.nodes.get(n.parentId ?? '')?.name} · {n.file}:{n.line}</option>)}</select></label>
      {!index.entries.length && <p>No HTTP route declarations recorded in this snapshot.</p>}</>}
      <p role="status">Showing {view.nodes.length}/{index.graph.nodes.length} nodes · {view.edges.length}/{index.graph.edges.length} relations. <strong>Omitted from this view: {view.omittedNodes} nodes, {view.omittedEdges} relations.</strong>{view.capped && ' Display limit reached.'}</p>
      <p className="flow-gap"><strong>Unknown continuation</strong>: {view.diagnostics.length} diagnostics directly attached to displayed nodes. Omitted counts are recorded relations outside this view. Injected-receiver calls / request→DB are not established. No edge does not prove absence.</p>
    </header>
    <div className="flow-toolbar" aria-label="Flow diagram controls">
      <button type="button" aria-label={navigation ? 'Zoom in scope' : 'Zoom in Flow'} onClick={() => zoom(.8)}>＋</button><button type="button" aria-label={navigation ? 'Zoom out scope' : 'Zoom out Flow'} onClick={() => zoom(1.25)}>－</button><button type="button" onClick={fit}>{navigation ? 'Fit scope' : 'Fit Flow'}</button>
      {selected && !relation && <>{navigation ? navigation.canOpen(selected.id) && <button type="button" onClick={() => navigation.onOpen(selected.id)}>Open {name(selected)}</button> : <button type="button" aria-expanded={state.expandedIds.has(selected.id)} onClick={() => onChange({ type: 'expand', id: selected.id, generation: state.generation })}>{state.expandedIds.has(selected.id) ? 'Collapse' : 'Expand'} relations of {name(selected)}</button>}
        <button type="button" onClick={() => onInspect(selected.id)}>Details / evidence for {name(selected)}</button></>}
    </div>
    {selectedEdge && <section id={`${prefix}-relation-${selectedEdge.id}`} className="selected-relation-summary" aria-label="Selected diagram relation" tabIndex={-1}>
      <h3>Selected relation</h3><p className="relation-description" aria-live="polite">{relationDescription(selectedEdge, index.nodes.get(selectedEdge.from)!, index.nodes.get(selectedEdge.to)!)}</p>
      <p>{relation ? 'Only this canonical relation and its endpoints.' : drawnEdge ? 'Highlighted in this diagram.' : 'Not drawn on this bounded page. Scope and display counts are unchanged.'} Display omissions are not unknown facts.</p>
      {relation ? <button type="button" onClick={relation.onBack}>Return to {relation.origin} exploration</button> : <button type="button" className="open-relation" onClick={onOpenRelation}>View this relation with both endpoints</button>}
      <button type="button" onClick={onInspectRelation}>Inspect selected relation evidence</button>
      <button type="button" onClick={() => { viewport.current?.focus({ preventScroll: true }); onSelectEdge(null); }}>Clear relation selection</button>
    </section>}
    <p className="relation-caption-notice">Read one relation at a time: select a line or use the directed text alternative below. Captions appear for the selected or keyboard-focused relation.</p>
    <svg ref={viewport} className="flow-viewport" role="group" aria-label={relation ? 'Connected static relation graph' : navigation ? 'Connected static scope graph' : 'Connected static Flow graph'} tabIndex={0} viewBox={`${camera.x} ${camera.y} ${camera.width} ${camera.height}`}
      onKeyDown={e => { if (e.target !== e.currentTarget) return; const delta = camera.width / 8; if (e.key.startsWith('Arrow')) { e.preventDefault(); setCamera(c => ({ ...c, x: c.x + (e.key === 'ArrowLeft' ? -delta : e.key === 'ArrowRight' ? delta : 0), y: c.y + (e.key === 'ArrowUp' ? -delta : e.key === 'ArrowDown' ? delta : 0) })); } }}
      onPointerDown={e => { if ((e.target as Element).closest('button,[role="button"]')) return; drag.current = { x: e.clientX, y: e.clientY, camera }; e.currentTarget.setPointerCapture(e.pointerId); }}
      onPointerMove={e => { const start = drag.current; if (start) setCamera({ ...start.camera, x: start.camera.x - (e.clientX - start.x) * start.camera.width / size.current.width, y: start.camera.y - (e.clientY - start.y) * start.camera.height / size.current.height }); }}
      onPointerUp={() => { drag.current = null; }} onPointerCancel={() => { drag.current = null; }}>
      <defs>{Object.entries(colors).map(([kind, color]) => <marker key={kind} id={`${prefix}-arrow-${kind}`} markerWidth="9" markerHeight="9" refX="8" refY="4" orient="auto" markerUnits="userSpaceOnUse"><path d="M 0 0 L 8 4 L 0 8 Z" fill={color} /></marker>)}</defs>
      {layout.lanes.map(lane => <g key={lane.key} role="group" aria-label={`Lane: ${lane.label}`}><rect className="flow-lane-frame" x={lane.x} y={lane.y} width={lane.width} height={lane.height} rx="12" /><text className="flow-lane-label" x={16} y={lane.y + 24}>{lane.label}</text></g>)}
      {[...layout.edges].sort((a, b) => Number(a.edge.id === selectedEdgeId) - Number(b.edge.id === selectedEdgeId)).map(({ edge, path, label, from, to }) => {
        const active = selectedEdge ? edge.id === selectedEdge.id : edge.from === selectedId || edge.to === selectedId;
        return <g key={edge.id} id={`${prefix}-edge-${edge.id}`} className={`flow-edge ${active ? 'flow-edge-active' : ''}`} role="button" tabIndex={0} aria-pressed={selectedEdgeId === edge.id}
          aria-label={`Relation: ${name(from.node)} → ${edgeCaption(edge, from.node)} → ${name(to.node)}`} data-edge-id={edge.id} data-from={edge.from} data-to={edge.to} data-kind={edge.kind}
          style={{ opacity: navigation?.focusEdgeIds ? navigation.focusEdgeIds.has(edge.id) ? 1 : .25 : selectedEdge && !active ? .3 : 1 }}
          {...pointerHandlers} onClick={() => onSelectEdge(edge.id)} onFocus={() => { if (!restoringFocus.current && !pointerFocusing.current && (label.x < camera.x || label.x > camera.x + camera.width || label.y < camera.y || label.y > camera.y + camera.height)) center(label.x, label.y); }}
          onKeyDown={e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onSelectEdge(edge.id); } }}>
          <path className="flow-edge-hit" d={path} /><path className="flow-edge-line" d={path} stroke={colors[edge.kind]} strokeDasharray={edge.kind === 'injects' || edge.kind === 'imports' ? '6 4' : undefined} markerEnd={`url(#${prefix}-arrow-${edge.kind})`} />
          <text className="flow-edge-label" x={label.x} y={label.y} textAnchor="middle" fill={colors[edge.kind]}>{edgeCaption(edge, from.node)}</text>
        </g>;
      })}
      {layout.nodes.map(({ node: n, x, y }) => {
        const { summary, skipped } = counts(n);
        return <foreignObject key={n.id} className="flow-node" data-node-id={n.id} data-selected={selectedId === n.id} x={x - 103} y={y - layout.nodeHeight / 2} width={206} height={layout.nodeHeight} style={{ opacity: navigation?.focusIds ? navigation.focusIds.has(n.id) ? 1 : .25 : strong.size && !strong.has(n.id) ? selectedEdge ? .65 : .9 : 1 }}>
          <button id={`${prefix}-node-${n.id}`} className={`flow-node-button flow-kind-${n.kind}`} type="button" aria-label={`${name(n)} [${n.kind}]`} aria-description={`${summary}. ${skipped}`} aria-pressed={selectedId === n.id} onClick={() => selectNode(n.id)}
            {...pointerHandlers} onFocus={() => { if (!relation && !restoringFocus.current && !pointerFocusing.current && (navigation || x - 103 < camera.x || x + 103 > camera.x + camera.width || y - 44 < camera.y || y + 44 > camera.y + camera.height || size.current.width < 500)) center(x, y); }}>
            <span className="flow-node-name">{name(n)}</span><small>{n.kind}</small><small>{summary}</small>{skipped && <small>{skipped}</small>}
          </button>
        </foreignObject>;
      })}
    </svg>
    <details className="flow-explanation"><summary>Legend / analysis scope</summary>
      <p>Static declarations, not a request trace. Placement has no execution order. {relation ? 'Selected endpoints are a presentation group, not a Module. Recorded memberships and lexical owners are in the text alternative.' : 'Lanes follow declared Module registrations; endpoint/method lanes inherit lexical ownership. Shared nodes occur once. Search may select a separate node without proving reachability.'}</p>
      <p>exposes = route declaration · Declared handler = endpoint depends_on · Requests token = injects, not implementation or call · calls = supported same-class target · contains = registration / lexical ownership · imports = binding use.</p>
      <p>Scope: {index.graph.metadata.callAnalysis.scope} / {index.graph.metadata.callAnalysis.mode}. Direct diagnostics count rows on the node itself. Skipped calls count recorded call sites in the method, owned methods or declared handler, including hidden methods. Counts overlap across cards. {navigation ? 'Open changes the explicit scope; selection never reveals siblings or methods.' : 'Expand adds one-hop incoming/outgoing relations only;'} limits 24 nodes / 48 edges. Zero diagnostics does not imply completeness. Drag background or focus the diagram and use arrow keys to pan; zoom and Fit controls change only coordinates.</p>
    </details>
    <details className="flow-alternative" open={relationMode}><summary>Text alternative · nodes and canonical directed relations</summary><div className="flow-alternative-body">
      <ul aria-label="Flow node list">{view.nodes.map(n => <li key={n.id}>{target(n)}<span>{counts(n).summary} {counts(n).skipped}</span><span>{n.kind === 'module' && !index.memberships.get(n.id)?.length ? `Module declaration: ${n.name}` : `Memberships: ${index.memberships.get(n.id)?.map(m => m.name).join(', ') || 'not recorded'}`}</span>{relation && (n.kind === 'method' || n.kind === 'endpoint') && n.parentId && <span>Lexical owner: {index.nodes.get(n.parentId)!.name}</span>}</li>)}</ul>
      <section aria-label="Canonical directed relations"><h3>Directed relations · evidence</h3><ul>{view.edges.map(e => <li key={e.id}><button type="button" aria-pressed={selectedEdgeId === e.id} onClick={() => onSelectEdge(e.id)}>{name(index.nodes.get(e.from)!)} → {relationshipLabel(e, index.nodes.get(e.from)!, index.nodes.get(e.to)!, false)} → {name(index.nodes.get(e.to)!)}</button></li>)}</ul></section>
    </div></details>
  </section>;
}
