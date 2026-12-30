import { CyclePanel } from './CyclePanel';
import { SourceLocation } from './SourceInspection';
import { useMemo, useRef, useState } from 'react';
import type { Declaration, SystemGraph, TraceFact } from './graph';
import { candidateDescription, navigationLabel } from './canvasView';
import { sourcePosition } from './NodeDetailsPanel';
import { diagnosticPage, graphDiagnostics, type DiagnosticFilters } from './graphDiagnostics';

type Props = {
  graph: SystemGraph;
  generation: number;
  visibleIds: ReadonlySet<string>;
  onNavigate: (id: string, generation: number) => void;
};
const allFilters: DiagnosticFilters = { severity: '', code: '', skippedOnly: false };

/** The caller keys this panel by import generation; selection never resets its state. */
export function AnalysisPanel({ graph, generation, visibleIds, onNavigate }: Props) {
  const model = useMemo(() => graphDiagnostics(graph), [graph]);
  const nodes = useMemo(() => new Map(graph.nodes.map(n => [n.id, n])), [graph]);
  const [open, setOpen] = useState(false);
  const [filters, setFilters] = useState(allFilters);
  const [limit, setLimit] = useState(50);
  const page = useMemo(() => diagnosticPage(model.rows, filters, limit), [model, filters, limit]);
  const calls = graph.metadata.callAnalysis;
  function filter(next: DiagnosticFilters) { setFilters(next); setLimit(50); }

  const snapshot = useRef<HTMLDetailsElement>(null);
  const diagnostics = useRef<HTMLHeadingElement>(null);
  const catalog = graph.metadata.sourceIndex?.catalog;
  function show(next: DiagnosticFilters) {
    filter(next);
    setOpen(true);
    snapshot.current!.open = true;
    requestAnimationFrame(() => diagnostics.current?.focus());
  }

  return <>
    <div className="coverage" role="group" aria-label="Analysis coverage">
      <strong>{graph.nodes.length === 0 ? 'Dependencies unknown' : 'Call sites'}</strong>
      {calls.examinedCalls > 0 && <span>{calls.emittedCalls} recorded of {calls.examinedCalls} examined</span>}
      {calls.skippedCalls > 0 && <button onClick={() => show({ ...allFilters, skippedOnly: true })}>{calls.skippedCalls} skipped</button>}
      {model.counts.warning > 0 && <button onClick={() => show({ ...allFilters, severity: 'warning' })}>{model.counts.warning} warning{model.counts.warning === 1 ? '' : 's'}</button>}
      {model.counts.error > 0 && <button onClick={() => show({ ...allFilters, severity: 'error' })}>{model.counts.error} error{model.counts.error === 1 ? '' : 's'}</button>}
      {calls.examinedCalls === 0 && <span>No call coverage recorded</span>}
    </div>
    {graph.metadata.sourceIndex?.cycles && <CyclePanel layers={graph.metadata.sourceIndex.cycles} />}
    {graph.metadata.sourceIndex?.trace && <TracePanel facts={graph.metadata.sourceIndex.trace} />}
    {catalog && <DeclarationList facts={catalog} expanded={!graph.nodes.length} />}
    <details className="snapshot-disclosure" ref={snapshot}>
    <summary>Snapshot analysis · {graph.nodes.length} nodes / {graph.edges.length} relations / {model.rows.length} diagnostics · source may have changed</summary>
    <section className="analysis-panel" aria-label="Analysis">
    <h2>Analysis snapshot</h2>
    <p>In file: {graph.nodes.length} nodes · {graph.edges.length} edges · {model.rows.length} diagnostics</p>
    <p>info: {model.counts.info} · warning: {model.counts.warning} · error: {model.counts.error}</p>
    {model.codes.includes('unsupported_rails_routes') && <p className="observations">
      <strong>Rails coverage unknown.</strong> Routes are outside the dependency graph. {catalog ? 'See the declaration catalog for syntax evidence.' : 'Run analyze with --catalog to inspect supported declarations.'}
    </p>}
    {graph.nodes.length === 0 && <p className="observations"><strong>Dependencies unknown.</strong> An empty graph does not establish that the project has no dependencies.</p>}
    {model.counts.error > 0 && <p className="error"><strong>Graph may be incomplete.</strong> Analyzer error diagnostics are recorded in this validated snapshot.</p>}
    <p>Analyzed at (UTC): <time dateTime={graph.metadata.analyzedAt}>{graph.metadata.analyzedAt}</time>.
      This is a snapshot; after source changes, re-run analysis and choose the graph again.</p>
    <p>Recorded call analysis — scope: <code>{calls.scope}</code>; mode: <code>{calls.mode}</code>.<br />
      Examined call sites: {calls.examinedCalls} · Emitted call sites: {calls.emittedCalls} · Skipped call sites: {calls.skippedCalls}</p>
    <p>These counters cover call sites in the recorded scope, not whole-repository coverage or relationship resolution.
      Emitted sites are not deduplicated calls edges. Zero calls or diagnostics does not guarantee complete analysis.</p>
    <p className="confidence-legend"><strong>confirmed</strong>: the stated static fact is confirmed. <strong>best_effort</strong>: limited heuristics or partial resolution.
      {' '}<strong>unsupported / unknown</strong>: unsupported relationships are not filled in by guessing.
      Confidence belongs to each evidence item, not to a diagnostic or a whole node; severity is shown as recorded.</p>
    <p><strong>Requests token / Requested by</strong>: injects confirms <code>requested_token</code>, not implementation selection after provider overrides, instance creation or runtime calls.</p>
    {!model.rows.length && <p>No analyzer diagnostics for this graph.</p>}
    <div className="analysis-actions">
      <button type="button" aria-expanded={open} aria-controls="diagnostic-list" onClick={() => setOpen(!open)}>{open ? 'Hide diagnostics' : 'Show diagnostics'}</button>
      {calls.skippedCalls > 0 && <button type="button" onClick={() => { filter({ ...allFilters, skippedOnly: true }); setOpen(true); }}>Show skipped-call diagnostics</button>}
    </div>
    <div id="diagnostic-list" hidden={!open}>
      <h3 tabIndex={-1} ref={diagnostics}>Analyzer diagnostics</h3>
      <div className="diagnostic-filters">
        <label>Diagnostic severity <select value={filters.severity} onChange={e => filter({ ...filters, severity: e.currentTarget.value })}>
          <option value="">All severities</option>{(['info', 'warning', 'error'] as const).map(s => <option key={s}>{s}</option>)}
        </select></label>
        <label>Diagnostic code <select value={filters.code} onChange={e => filter({ ...filters, code: e.currentTarget.value })}>
          <option value="">All codes</option>{model.codes.map(code => <option key={code}>{code}</option>)}
        </select></label>
        <label><input type="checkbox" checked={filters.skippedOnly} onChange={e => filter({ ...filters, skippedOnly: e.currentTarget.checked })} />Skipped-call diagnostics only</label>
        <button type="button" onClick={() => filter(allFilters)}>Reset diagnostic filters</button>
      </div>
      {filters.skippedOnly && <p>Showing diagnostics with recorded skippedCount. Severity: {filters.severity || 'all'}; code: {filters.code || 'all'}. Each row identifies its method and reason; counts are call sites.</p>}
      <p role="status">{model.rows.length} total diagnostics · {page.total} match · {page.rows.length} displayed</p>
      {!!model.rows.length && !page.total && <p>No diagnostics match these filters.</p>}
      <ul className="diagnostic-rows">{page.rows.map(({ key, diagnostic: d }) => {
        const node = d.relatedNodeId === undefined ? undefined : nodes.get(d.relatedNodeId)!;
        return <li key={key}>
          <strong>{d.severity} / {d.code}</strong><p>{d.message}</p><p>{sourcePosition(d)}</p><SourceLocation value={d} label={d.code} />
          {d.skippedCount !== undefined && <p>1 diagnostic · Skipped call sites: {d.skippedCount}</p>}
          {node ? <><button type="button" onClick={() => onNavigate(node.id, generation)}>
            {navigationLabel(node, visibleIds)}: [{node.kind}] {node.name}
            <small>{candidateDescription(node, nodes)}</small>
          </button><details><summary>Node ID</summary><code>{node.id}</code></details></> : <p>{d.file ? 'File notice' : 'Global notice'} — no related node recorded.</p>}
        </li>;
      })}</ul>
      {page.rows.length < page.total && <button type="button" onClick={() => setLimit(current => current + 50)}>Show 50 more diagnostics</button>}
    </div>
    </section>
    </details>
  </>;
}

function DeclarationList({ facts, expanded }: { facts: Declaration[]; expanded: boolean }) {
  const [query, setQuery] = useState('');
  const [limit, setLimit] = useState(40);
  const [unknown, setUnknown] = useState(false);
  const needle = query.trim().toLowerCase();
  const hits = useMemo(() => facts.filter(f => (!unknown || f.kind === 'unknown') &&
    (!needle || [f.file, f.kind, f.name, f.target].some(s => s?.toLowerCase().includes(needle)))), [facts, unknown, needle]);
  const gaps = useMemo(() => facts.filter(f => f.kind === 'unknown').length, [facts]);
  return <details className="declarations" open={expanded}>
    <summary>Declaration catalog · {facts.length} entries · {gaps} syntax gaps</summary>
    <p>These are static declarations and file conventions. Verify runtime routes, resource expansion and model bindings in source.</p>
    <div className="catalog-controls">
      <label>Filter declarations <input type="search" placeholder="File, name or route" value={query}
        onChange={e => { setQuery(e.target.value); setLimit(40); }} /></label>
      <label><input type="checkbox" checked={unknown} onChange={e => { setUnknown(e.target.checked); setLimit(40); }} /> Unknown only</label>
      <span role="status">{hits.length} matches</span>
    </div>
    <ul>{hits.slice(0, limit).map((f, i) =>
      <li key={i}>
        <span>{f.kind.replaceAll('_', ' ')}</span>
        <strong>{f.name} {f.target && <button onClick={() => { setQuery(f.target!); setLimit(40); }}>{f.target}</button>}</strong>
        <code>{f.file}:{f.line}</code>
        {!f.file.endsWith('.rb') && <SourceLocation value={f} label={f.name} />}
      </li>)}</ul>
    {hits.length > limit && <button type="button" onClick={() => setLimit(limit + 40)}>Show 40 more declarations</button>}
  </details>;
}

function TracePanel({ facts }: { facts: TraceFact[] }) {
  const [query, setQuery] = useState('');
  const [focus, setFocus] = useState('');
  const [direction, setDirection] = useState('both');
  const [limit, setLimit] = useState(40);
  const [gaps, setGaps] = useState(false);
  const matches = useMemo(() => {
    const search = query.trim().toLowerCase();
    return facts.filter(f => {
      if (gaps && f.kind !== 'unknown') return false;
      if (focus) {
        if (f.kind === 'unknown') return f.from === focus || (direction !== 'outgoing' && f.to === focus);
        return (direction !== 'incoming' && f.from === focus) || (direction !== 'outgoing' && f.to === focus);
      }
      return !search || [f.from, f.to, f.file, f.kind, f.note].some(s => s.toLowerCase().includes(search));
    });
  }, [facts, query, focus, direction, gaps]);

  function choose(key: string) {
    setFocus(key);
    setDirection('both');
    setGaps(false);
    setLimit(40);
  }
  return <details className="declarations trace-panel" open>
    <summary>Calls and columns · {facts.length} observations</summary>
    <p>Follow a symbol to see its direct callers, query fields and mappings. Lines cite static syntax. UNKNOWN entries explain gaps and unverified matches. Runtime dispatch and implicit fields remain unknown.</p>
    <div className="catalog-controls">
      <label>Find a method or column <input type="search" value={query} placeholder="User.email, findOne, file…"
        onChange={e => { setQuery(e.target.value); setFocus(''); setLimit(40); }} /></label>
      <label><input type="checkbox" checked={gaps} onChange={e => { setGaps(e.target.checked); setLimit(40); }} /> Unknown only</label>
      <span role="status">{matches.length} matches</span>
    </div>
    {focus && <div className="catalog-controls">
      <strong>{focus}</strong>
      <label>Direction <select value={direction} onChange={e => { setDirection(e.target.value); setLimit(40); }}>
        <option value="both">Both</option><option value="incoming">Used by</option><option value="outgoing">Uses</option>
      </select></label>
      <button onClick={() => choose('')}>Back to search</button>
    </div>}
    {!matches.length && <p>No recorded matches. Missing evidence cannot establish safety.</p>}
    <ul>{matches.slice(0, limit).map((f, i) =>
      <li key={i}>
        <span>{f.kind === 'unknown' ? 'UNKNOWN' : f.kind}</span>
        <strong><button onClick={() => choose(f.from)}>{f.from}</button>
          {f.kind !== 'unknown' && f.from !== f.to && <> → <button onClick={() => choose(f.to)}>{f.to}</button></>}</strong>
        <code>{f.file}:{f.line}</code>
        <small>{f.candidate && <>Possible name match · Database identity unknown · </>}{f.kind === 'unknown' && f.to !== '?' && f.to !== f.from && <>Unverified target {f.to} · </>}{f.note}</small>
        {/\.tsx?$/.test(f.file) && <SourceLocation value={f} label={f.from} />}
      </li>)}</ul>
    {matches.length > limit && <button onClick={() => setLimit(limit + 40)}>Show 40 more observations</button>}
  </details>;
}
