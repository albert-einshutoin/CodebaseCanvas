import { useMemo } from 'react';
import { flowNodeName } from './flowGeometry';
import type { CanvasAction, CanvasState } from './canvasState';
import type { FlowIndex } from './flowView';
import { componentKinds, navigationGroups, scopeLabel, type projectNavigation } from './navigation';

type Props = { index: FlowIndex; state: CanvasState; view: ReturnType<typeof projectNavigation>; onChange: (action: CanvasAction) => void };
export function ScopeBreadcrumb({ index, state, onChange }: Pick<Props, 'index' | 'state' | 'onChange'>) {
  const memberships = state.scope.kind === 'component' ? index.memberships.get(state.scope.id) ?? [] : [];
  return <nav className="scope-breadcrumb" aria-label="Scope breadcrumb">
    <p>Current scope: <strong aria-current="page">{scopeLabel(index, state.scope)}</strong></p>
    {state.scope.kind === 'component' && <p>Recorded Module memberships: {memberships.map(n => n.name).join(', ') || 'not recorded'}</p>}
    {!!state.trail.length && <div><span>Return to visited scopes</span><ol aria-label="Visited scopes">{state.trail.map((frame, i) => <li key={i}>
      <button type="button" onClick={() => onChange({ type: 'back', index: i })}>{scopeLabel(index, frame.scope)}</button>
    </li>)}</ol></div>}
  </nav>;
}
export function ScopeNavigation({ index, state, view, onChange }: Props) {
  const groups = useMemo(() => navigationGroups(index), [index]);
  return <section className="scope-navigation" aria-label="Bounded navigation">
    <p role="status">Current scope: {scopeLabel(index, state.scope)}. Selection and zoom do not expand it. Return using the breadcrumb.</p>
    {state.scope.kind === 'impact' && <p>One hop from the selected node. Includes only recorded incoming and outgoing relations. Check their directions and evidence before changing code.</p>}
    {state.scope.kind === 'overview' && <>
      <p>Modules below are canonical declarations. No inferred Module relationships. These counts are groups, not graph nodes:</p>
      <div className="scope-groups"><button type="button" onClick={() => onChange({ type: 'drill', scope: { kind: 'shared' } })}>Shared / multiple memberships ({groups.shared.length})</button>
        <button type="button" onClick={() => onChange({ type: 'drill', scope: { kind: 'unassigned' } })}>Membership not recorded ({groups.unassigned.length})</button></div>
    </>}
    <p>{view.scopeTotal} scope candidates · {view.matchingTotal} match kind filters · page {view.page + 1}/{view.pages}. Snapshot: {index.graph.diagnostics.length} diagnostics. The diagram separates direct diagnostics from display omissions. Relations beyond 48 remain in node Details.</p>
    <div className="scope-pages"><button type="button" disabled={view.page === 0} onClick={() => onChange({ type: 'page', page: view.page - 1 })}>Previous scope page</button>
      <button type="button" disabled={view.page + 1 >= view.pages} onClick={() => onChange({ type: 'page', page: view.page + 1 })}>Next scope page</button></div>
    {!view.nodes.length && <p>No nodes on this scope with these filters. Reset kind filters or return using the breadcrumb.</p>}
    <details className="scope-node-list"><summary>Scope nodes · select or open ({view.nodes.length})</summary><ul aria-label="Scope nodes">{view.nodes.map(n => <li key={n.id}>
      <button type="button" aria-pressed={state.selectedNodeId === n.id} onClick={() => onChange({ type: 'select', id: n.id })}>Select {n.kind === 'endpoint' ? flowNodeName(n, index) : n.name} [{n.kind}]</button>
      {(n.kind === 'module' || componentKinds.has(n.kind)) && (!('id' in state.scope) || state.scope.id !== n.id) && <button type="button" onClick={() => onChange({ type: 'drill', scope: { kind: n.kind === 'module' ? 'module' : 'component', id: n.id } })}>Open {n.name}</button>}
      <small>{n.file}:{n.line} · Memberships: {index.memberships.get(n.id)?.map(m => m.name).join(', ') || (n.kind === 'module' ? n.name : 'not recorded')}</small>
    </li>)}</ul></details>
  </section>;
}
