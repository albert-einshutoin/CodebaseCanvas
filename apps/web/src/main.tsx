import demo from '../../../examples/nestjs-sample/expected-graph.json';
import { useMemo, useRef, useState, type ChangeEvent } from 'react';
import { createRoot } from 'react-dom/client';
import './style.css';
import { AnalysisPanel } from './AnalysisPanel';
import { SourceAccess } from './SourceInspection';
import { NodeDetails } from './NodeDetailsPanel';
import { nodeDetails } from './nodeDetails';
import { CanvasControls } from './CanvasControls';
import { directNeighborhood } from './canvasView';
import { ScopeBreadcrumb, ScopeNavigation } from './ScopeNavigation';
import { componentKinds, projectNavigation, scopeKey, scopeLabel } from './navigation';
import { FlowView, type DiagramReturnRequest } from './FlowDiagram';
import { TaskLookup } from './TaskLookup';
import { flowIndex, initialFlowState, projectFlow, projectRelation, transitionFlowState, type FlowAction } from './flowView';
import { initialCanvasState, transitionCanvasState, type CanvasAction } from './canvasState';
import { readGraphFile, type SystemGraph } from './graph';
import { beginBenchmark, benchmarkMark } from './benchmarkTiming';

type ImportState =
  | { kind: 'idle' }
  | { kind: 'loading'; fileName: string }
  | { kind: 'loaded'; fileName: string; graph: SystemGraph; demo: boolean }
  | { kind: 'error'; fileName: string; message: string; details: string[] };

function App() {
  const [state, setState] = useState<ImportState>({ kind: 'idle' });
  const [canvasState, setCanvasState] = useState(() => initialCanvasState(0));
  const importSequence = useRef(0);
  const [inspectRequest, setInspectRequest] = useState<{ id: string | null; sequence: number } | null>(null);
  const inspectSequence = useRef(0);
  const [mode, setMode] = useState<'module' | 'flow'>('module');
  const [flowEdgeId, setFlowEdgeId] = useState<string | null>(null);
  const [flowState, setFlowState] = useState(() => initialFlowState(0));
  const [flowSelectedId, setFlowSelectedId] = useState<string | null>(null);
  const [scopeEdgeId, setScopeEdgeId] = useState<string | null>(null);
  const [relationOriginEdgeId, setRelationOriginEdgeId] = useState<string | null>(null);
  const [returnRequest, setReturnRequest] = useState<DiagramReturnRequest | null>(null);
  const [copyEpoch, setCopyEpoch] = useState(0);

  async function handleFileChange(event: ChangeEvent<HTMLInputElement>) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    input.value = '';
    if (file) await openGraph(file, false);
  }

  async function openGraph(file: File, sample: boolean) {

    const sequence = ++importSequence.current;
    beginBenchmark(sequence);
    setState({ kind: 'loading', fileName: file.name });
    setCanvasState(initialCanvasState(sequence));
    setFlowState(initialFlowState(sequence));
    setFlowEdgeId(null);
    setScopeEdgeId(null);
    setRelationOriginEdgeId(null);
    setFlowSelectedId(null);
    setReturnRequest(null);
    setMode('module');
    setInspectRequest(null);
    const result = await readGraphFile(file, step => benchmarkMark(sequence, step));
    if (sequence !== importSequence.current) return;
    if (result.ok) benchmarkMark(sequence, 'canvas_start');
    setState(result.ok
      ? { kind: 'loaded', fileName: file.name, graph: result.graph, demo: sample }
      : { kind: 'error', fileName: file.name, message: result.message, details: result.details });
  }

  const graph = state.kind === 'loaded' ? state.graph : undefined;
  const flow = useMemo(() => graph ? flowIndex(graph) : undefined, [graph]);
  const errorCount = flow?.errorCount ?? 0;
  const view = useMemo(() => flow ? projectNavigation(flow, canvasState) : undefined, [flow, canvasState.scope, canvasState.scopePage, canvasState.enabledKinds]);
  const neighborhood = useMemo(() => flow && view ? directNeighborhood(flow, view, canvasState.neighborhoodAnchorId) : null, [flow, view, canvasState.neighborhoodAnchorId]);
  const flowView = useMemo(() => flow ? projectFlow(flow, flowState, flowSelectedId) : undefined, [flow, flowState, flowSelectedId]);
  const selectedFlowEdge = flow?.edges.get(flowEdgeId ?? '');
  const selectedScopeEdge = flow?.edges.get(scopeEdgeId ?? '');
  const selectedId = mode === 'flow' ? flowSelectedId : canvasState.selectedNodeId;
  const selectedEdge = mode === 'flow' ? selectedFlowEdge : selectedScopeEdge;
  const relationView = useMemo(() => relationOriginEdgeId !== null && flow ? projectRelation(flow, selectedEdge!.id) : undefined, [flow, relationOriginEdgeId, selectedEdge]);
  const activeFlowView = relationView ?? (mode === 'flow' ? flowView : undefined);
  const activeView = activeFlowView ? { visibleIds: activeFlowView.visibleIds, matchedIds: activeFlowView.visibleIds, ancestorIds: new Set<string>() } : view;
  const details = useMemo(() => graph ? nodeDetails(graph, selectedId) : undefined, [graph, selectedId]);

  const selectedNode = selectedId ? flow?.nodes.get(selectedId) : undefined;

  function changeCanvas(action: CanvasAction) {
    if (state.kind !== 'loaded') return;
    if (action.type === 'navigate' && action.generation !== canvasState.generation) return;
    setRelationOriginEdgeId(null);
    if (action.type !== 'query' && action.type !== 'neighbors' && action.type !== 'clear-neighbors') {
      setInspectRequest(null);
      setReturnRequest(null);
      if (mode === 'flow') setFlowEdgeId(null); else setScopeEdgeId(null);
    }
    if (mode === 'flow' && (action.type === 'navigate' || action.type === 'select')) {
      if (action.type === 'navigate' && action.generation !== canvasState.generation) return;
      setFlowSelectedId(action.id);
      if (action.id && flow?.nodes.get(action.id)?.kind === 'endpoint') {
        setFlowState(current => transitionFlowState(flow, current, { type: 'entry', id: action.id!, generation: canvasState.generation }));
      }
      return;
    }
    setCanvasState(current => transitionCanvasState(state.graph, current, action));
  }

  function changeFlow(action: FlowAction) {
    setRelationOriginEdgeId(null);
    setFlowEdgeId(null);
    setReturnRequest(null);
    if (flow) setFlowState(current => transitionFlowState(flow, current, action));
  }
  function changeMode(next: 'module' | 'flow') {
    restoreRelationOrigin();
    setInspectRequest(null);
    setReturnRequest(null);
    setMode(next);
  }
  function openEndpointInFlow() {
    if (selectedNode?.kind !== 'endpoint') return;
    changeFlow({ type: 'entry', id: selectedNode.id, generation: canvasState.generation });
    setFlowSelectedId(selectedNode.id);
    changeMode('flow');
  }
  function openScope(id: string) {
    if (!flow) return;
    const n = flow.nodes.get(id)!;
    changeCanvas({ type: 'drill', scope: { kind: n.kind === 'module' ? 'module' : 'component', id } });
  }
  function returnToSelection() {
    setCopyEpoch(current => current + 1);
    if (selectedEdge || selectedId) setReturnRequest({ kind: selectedEdge ? 'edge' : 'node', id: selectedEdge?.id ?? selectedId!, sequence: ++inspectSequence.current });
  }
  function selectRelation(id: string | null) {
    if (!id) setRelationOriginEdgeId(null);
    if (mode === 'flow') setFlowEdgeId(id); else setScopeEdgeId(id);
    setInspectRequest(null);
    setReturnRequest(id ? { kind: 'edge', id, sequence: ++inspectSequence.current } : null);
  }
  function openRelation() {
    if (!selectedEdge) return;
    setRelationOriginEdgeId(selectedEdge.id);
    setInspectRequest(null);
    setReturnRequest({ kind: 'edge', id: selectedEdge.id, sequence: ++inspectSequence.current });
  }
  function restoreRelationOrigin() {
    const id = relationOriginEdgeId;
    setRelationOriginEdgeId(null);
    if (id) { if (mode === 'flow') setFlowEdgeId(id); else setScopeEdgeId(id); }
    return id;
  }
  function closeRelation() {
    const id = restoreRelationOrigin();
    setInspectRequest(null);
    setReturnRequest(id ? { kind: 'edge', id, sequence: ++inspectSequence.current, focusEntry: true } : null);
  }

  return (
    <main className={state.kind === 'loaded' ? 'wide' : undefined}>
      <header className="app-header">
        <h1><svg aria-hidden="true" viewBox="0 0 32 32" width="32" height="32"><rect width="32" height="32" rx="9" fill="#126456" /><path d="M8 9h8v14h8M8 16h8" stroke="white" strokeWidth="2" fill="none" />{[[8,9],[8,16],[24,23]].map(([x,y]) => <circle key={y} cx={x} cy={y} r="3" fill="#b6f3db" />)}</svg> CodebaseCanvas</h1>
        {state.kind === 'loaded' && <span className="file-label">{state.demo ? 'Demo · NestJS sample' : state.fileName}</span>}
      </header>
      {state.kind !== 'loaded' && <section className="welcome">
        <p className="eyebrow">NestJS · Local code explorer</p>
        <h2>Trace an API from route to source.</h2>
        <p>Explore modules, follow dependencies and copy the evidence for a code change. Your graph stays in this browser.</p>
        <button type="button" className="start-demo" onClick={() => void openGraph(new File([JSON.stringify(demo)], 'nestjs-demo.json'), true)}>Try the NestJS sample <span aria-hidden="true">→</span></button>
        <p className="hint">A hand-authored demo. Start with <strong>POST /auth/login</strong>. No setup required.</p>
      </section>}
      <details open={state.kind !== 'loaded'} className="import-help"><summary>Open / replace local graph</summary>
        <label htmlFor="graph-file">Choose graph.json</label>
        <input id="graph-file" type="file" accept=".json,application/json" onChange={event => void handleFileChange(event)} />
        <details className="setup"><summary>Analyze your own project</summary>
          <p>First add <code>.codebasecanvas/</code> to the target repository’s <code>.gitignore</code>. From a CodebaseCanvas checkout with Rust installed, run</p>
          <pre>cargo run --locked -p codebasecanvas-analyzer -- analyze "&lt;absolute repository path&gt;"</pre>
          <p>Choose <code>&lt;repo&gt;/.codebasecanvas/graph.json</code> above. On macOS, press ⌘⇧G in the file picker to enter the path.</p>
          <p>For cross-file calls, query fields and migration impact, append <code>--trace</code>. This records identifiers and file fingerprints, including SQL and Ruby inputs.</p>
          <p>For TypeScript declarations, Next.js file routes and Rails conventions, append <code>--catalog</code>. This includes fingerprints and names from controllers, models and routes. Re-run after changes.</p>
          <p>For a smaller AI input, use the same CLI with <code>mermaid &lt;repo&gt; --focus &quot;ClassName&quot;</code>. Inspect labels and file paths before sharing.</p>
          <p>For source previews, follow <code>docs/LOCAL_TRIAL.md</code> to start the optional local helper. Permission is scoped to that session.</p>
        </details>
      </details>
      {state.kind === 'loading' && <p role="status">Reading {state.fileName}…</p>}
      {state.kind === 'error' && (
        <section className="message error" role="alert">
          <h2>{state.message}</h2>
          <ul>{state.details.map(detail => <li key={detail}>{detail}</li>)}</ul>
        </section>
      )}
      {state.kind === 'loaded' && (
        <SourceAccess key={canvasState.generation} selectionKey={JSON.stringify([selectedId, selectedEdge?.id, mode, canvasState.scope, canvasState.scopePage, relationOriginEdgeId !== null])} metadata={state.graph.metadata} demo={state.demo} onReturn={returnToSelection}>
          <section className={errorCount ? 'message partial' : 'message success'} role={errorCount ? 'alert' : 'status'}>
            <h2>{errorCount ? `Partial analysis · ${errorCount} analyzer error${errorCount === 1 ? '' : 's'}. Graph format validated.` : 'Graph loaded and validated'}</h2>
            <p>{state.fileName} is kept in browser memory.</p>
            <dl>
              <dt>Schema</dt><dd>{state.graph.schemaVersion}</dd>
            </dl>
          </section>
          <AnalysisPanel key={canvasState.generation} graph={state.graph} generation={canvasState.generation} visibleIds={activeView!.visibleIds}
            onNavigate={(id, generation) => changeCanvas({ type: 'navigate', id, generation })} />
          {(state.graph.nodes.length > 0 || !(state.graph.metadata.sourceIndex?.catalog?.length || state.graph.metadata.sourceIndex?.trace?.length)) && <>
          <div className="view-switch" role="group" aria-label="Graph view">
            <button type="button" aria-pressed={mode === 'module'} onClick={() => changeMode('module')}>Module Canvas</button>
            <button type="button" aria-pressed={mode === 'flow'} onClick={() => changeMode('flow')}>I/O Flow View</button>
            {mode === 'module' && selectedNode?.kind === 'endpoint' && <button type="button" onClick={openEndpointInFlow}>Open selected endpoint in Flow</button>}
          </div>
          <TaskLookup key={canvasState.generation} graph={state.graph}
            select={node => changeCanvas({ type: 'navigate', id: node.id, generation: canvasState.generation })} />
          <div className="graph-workspace flow-workspace">
          <div className="exploration-controls" hidden={relationOriginEdgeId !== null}>
          <CanvasControls searchOnly={mode === 'flow'} graph={state.graph} state={{ ...canvasState, selectedNodeId: selectedId }} view={activeView!} neighborhood={neighborhood} onChange={changeCanvas} />
          {mode === 'module' && <ScopeNavigation index={flow!} state={canvasState} view={view!} onChange={changeCanvas} />}
          <p className="selection-status" aria-live="polite">
            {selectedNode ? `Selected: [${selectedNode.kind}] ${selectedNode.name}` : 'Select a node to see its kind and name.'}
          </p>
          </div>
            <div hidden={mode !== 'flow' || relationOriginEdgeId !== null}><FlowView key={`flow-${canvasState.generation}`} returnRequest={mode === 'flow' && relationOriginEdgeId === null ? returnRequest : null} index={flow!} view={flowView!} state={flowState} selectedId={flowSelectedId} selectedEdgeId={mode === 'flow' && relationOriginEdgeId !== null ? relationOriginEdgeId : selectedFlowEdge?.id ?? null}
              onSelectEdge={selectRelation} onOpenRelation={openRelation} onInspectRelation={() => setInspectRequest({ id: selectedId, sequence: ++inspectSequence.current })}
              onInspect={id => { changeCanvas({ type: 'navigate', id, generation: canvasState.generation }); setInspectRequest({ id, sequence: ++inspectSequence.current }); }}
              onChange={changeFlow} onNavigate={id => changeCanvas({ type: 'navigate', id, generation: canvasState.generation })} /></div>
            <div hidden={mode !== 'module' || relationOriginEdgeId !== null}><FlowView key={`module-${canvasState.generation}`} returnRequest={mode === 'module' && relationOriginEdgeId === null ? returnRequest : null} index={flow!} view={view!} state={flowState} selectedId={canvasState.selectedNodeId} selectedEdgeId={mode === 'module' && relationOriginEdgeId !== null ? relationOriginEdgeId : selectedScopeEdge?.id ?? null}
              navigation={{ title: scopeLabel(flow!, canvasState.scope), breadcrumb: <ScopeBreadcrumb index={flow!} state={canvasState} onChange={changeCanvas} />, cameraKey: `${scopeKey(canvasState.scope)}:${view!.page}`, focusRequest: canvasState.focusRequest, focusIds: neighborhood?.nodeIds, focusEdgeIds: neighborhood?.edgeIds,
                onOpen: openScope, canOpen: id => { const n = flow!.nodes.get(id)!; return (n.kind === 'module' || componentKinds.has(n.kind)) && (!('id' in canvasState.scope) || canvasState.scope.id !== id); } }}
              onSelectEdge={selectRelation} onOpenRelation={openRelation} onInspectRelation={() => setInspectRequest({ id: selectedId, sequence: ++inspectSequence.current })}
              onInspect={id => setInspectRequest({ id, sequence: ++inspectSequence.current })} onChange={changeFlow}
              onNavigate={id => changeCanvas({ type: 'select', id })} /></div>
            {relationView && <FlowView key={`relation-${canvasState.generation}`} index={flow!} view={relationView} state={flowState} selectedId={null} selectedEdgeId={selectedEdge!.id}
              relation={{ origin: mode === 'flow' ? 'Flow' : 'Module', onBack: closeRelation }} returnRequest={returnRequest}
              onSelectEdge={selectRelation} onOpenRelation={openRelation} onInspectRelation={() => setInspectRequest({ id: selectedId, sequence: ++inspectSequence.current })}
              onNavigate={id => changeCanvas({ type: 'navigate', id, generation: canvasState.generation })}
              onInspect={id => changeCanvas({ type: 'navigate', id, generation: canvasState.generation })} onChange={changeFlow} />}
            <NodeDetails edge={selectedEdge} viewMode={mode} inspectRequest={inspectRequest?.id === selectedId ? inspectRequest.sequence : 0}
              onReturn={selectedEdge || selectedId ? returnToSelection : undefined} key={JSON.stringify([canvasState.generation, selectedId, selectedEdge?.id, mode])} graph={state.graph} details={details} visibleIds={activeView!.visibleIds}
              copyKey={JSON.stringify([relationOriginEdgeId !== null, copyEpoch])}
              onSelectRelation={selectRelation}
              onClose={() => changeCanvas({ type: 'select', id: null })}
              onNavigate={id => changeCanvas({ type: 'navigate', id, generation: canvasState.generation })} />
          </div>
          </>}
        </SourceAccess>
      )}
    </main>
  );
}

createRoot(document.getElementById('root')!).render(<App />);
