import { flowNodeName } from './flowGeometry';
import { flowIndex } from './flowView';
import { useMemo } from 'react';
import type { SystemGraph } from './graph';
import type { CanvasAction, CanvasState } from './canvasState';
import { candidateDescription, defaultKinds, kindOptions, navigationLabel, searchIndex, searchNodes, type Neighborhood, type ViewProjection } from './canvasView';

type Props = { graph: SystemGraph; state: CanvasState; view: ViewProjection; neighborhood: Neighborhood; onChange: (action: CanvasAction) => void; searchOnly?: boolean };
export function CanvasControls({ graph, state, view, neighborhood, onChange, searchOnly = false }: Props) {
  const index = useMemo(() => searchIndex(graph), [graph]);
  const flow = flowIndex(graph);
  const { nodes, memberships } = flow;
  const results = useMemo(() => searchNodes(index, state.query), [index, state.query]);
  const anchor = nodes.get(state.neighborhoodAnchorId ?? '');
  return <><section className="view-controls" aria-label="Search, filters and dependency focus">
    <label htmlFor="symbol-search">Search symbols</label>
    <input id="symbol-search" type="search" value={state.query} placeholder="Name, route or import"
      onChange={event => onChange({ type: 'query', query: event.currentTarget.value })} />
    <p role="status">{results.empty ? 'Search the full snapshot, including hidden nodes and methods.'
      : `${results.total} matches · showing ${results.nodes.length} (limit 50).${results.total > 50 ? ' Refine your search to see other matches.' : ''}`}</p>
    {!!results.nodes.length && <ul className="search-results" aria-label="Search results">{results.nodes.map(node => <li key={node.id}>
      <button type="button" data-result-id={node.id} onClick={() => onChange({ type: 'navigate', id: node.id, generation: state.generation })}>
        {navigationLabel(node, view.visibleIds, searchOnly ? 'flow' : 'module')}: [{node.kind}] {node.name}
        <small>{candidateDescription(node, nodes)}</small>
        <small>{memberships.get(node.id)?.map(m => m.name).join(' · ')}</small>
      </button><details><summary aria-label={`Node ID for ${flowNodeName(node, flow)}`}>Node ID</summary><code>{node.id}</code></details>
    </li>)}</ul>}
    {!searchOnly && <details className="filter-disclosure"><summary>Kind filters within scope</summary><fieldset><legend>Visible node kinds</legend><div className="kind-options">{kindOptions.map(([kind, label]) => <label key={kind}>
      <input type="checkbox" checked={state.enabledKinds.has(kind)} onChange={event => {
        const kinds = new Set(state.enabledKinds);
        if (event.currentTarget.checked) kinds.add(kind); else kinds.delete(kind);
        onChange({ type: 'kinds', kinds });
      }} />{label}
    </label>)}</div>
      <button type="button" onClick={() => onChange({ type: 'kinds', kinds: defaultKinds() })}>Reset kind filters</button>
      <button type="button" onClick={() => onChange({ type: 'kinds', kinds: new Set() })}>Hide all kinds</button>
    </fieldset>
    <p>{view.matchedIds.size} matching nodes + {view.ancestorIds.size} required scope anchors = {view.visibleIds.size} displayed nodes.
      Kind filters apply within this scope. Required scope anchors remain even when their kind is off.</p>
    <p>Depth 1, incoming and outgoing static relationships. Other elements are dimmed; this is not an execution path or recursive dependency view.</p></details>}
  </section>
    {!searchOnly && <div className="neighborhood-controls" role="region" aria-label="Dependency focus controls">
      <button type="button" disabled={!state.selectedNodeId} onClick={() => onChange({ type: 'neighbors', generation: state.generation })}>Focus neighbors</button>
      {state.selectedNodeId && <button type="button" onClick={() => onChange({ type: 'drill', scope: { kind: 'impact', id: state.selectedNodeId! } })}>Direct impact</button>}
      {anchor && neighborhood && <><strong>Focus: [{anchor.kind}] {anchor.name}</strong><span>{neighborhood.nodeIds.size - 1} direct neighbors highlighted. Direct relations: {neighborhood.total} in snapshot · {neighborhood.onPage} between nodes on this page · {neighborhood.edgeIds.size} drawn.</span>
        <button type="button" onClick={() => onChange({ type: 'clear-neighbors' })}>Clear focus</button></>}
    </div>}
  </>;
}
