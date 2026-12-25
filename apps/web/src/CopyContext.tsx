import { useEffect, useRef, useState } from 'react';
import { flowIndex } from './flowView';
import type { SystemGraph } from './graph';
import { generateContextMarkdown, generateRelationContextMarkdown } from './contextMarkdown';
import { createCopyController, type CopyState } from './contextClipboard';
import { relationDescription } from './nodeDetails';

type ContextTarget = { kind: 'node'; id: string } | { kind: 'edge'; id: string };

/** Parent keys this control by import generation and selection; no Canvas actions are dispatched. */
export function CopyContext({ graph, target }: { graph: SystemGraph; target: ContextTarget }) {
  const [state, setState] = useState<CopyState>({ kind: 'idle' });
  const controller = useRef<ReturnType<typeof createCopyController> | null>(null);
  const [preview, setPreview] = useState<string>();
  const { nodes, edges } = flowIndex(graph);
  const edge = target.kind === 'edge' ? edges.get(target.id) : undefined;
  const relation = target.kind === 'edge';
  const name = relation ? (edge ? relationDescription(edge, nodes.get(edge.from)!, nodes.get(edge.to)!) : 'unavailable relation') : nodes.get(target.id)?.name ?? 'component';
  useEffect(() => () => { controller.current?.dispose(); }, []);
  const generate = () => (relation ? generateRelationContextMarkdown(graph, target.id) : generateContextMarkdown(graph, target.id)).markdown;
  function copy() {
    if (!controller.current) controller.current = createCopyController(
      generate,
      typeof navigator !== 'undefined' && navigator.clipboard?.writeText
        ? text => navigator.clipboard.writeText(text) : undefined,
      setState,
    );
    void controller.current.copy();
  }
  return <section className="copy-context" aria-label={relation ? 'Copy selected relation context' : 'Copy component context'}>
    <button type="button" onClick={copy} disabled={state.kind === 'pending'} aria-label={relation ? `Copy relation context: ${name}` : `Copy Context for ${name}`}>{relation ? 'Copy relation context' : 'Copy Context'}</button>
    <details onToggle={event => {
      if (!event.currentTarget.open) return;
      try { setPreview(generate()); }
      catch { setPreview('Context generation failed.'); }
    }}>
      <summary>Preview Markdown</summary>
      <textarea readOnly aria-label="Context preview" rows={12} value={preview ?? ''} />
    </details>
    <p role="status" aria-live="polite">
      {state.kind === 'pending' && (relation ? `Copying relation context: ${name}…` : `Copying Context for ${name}…`)}
      {state.kind === 'copied' && (relation ? `Copied relation context: ${name}.` : `Copied Context for ${name}.`)}
      {state.kind === 'busy' && 'Another clipboard write is still pending. Wait, then copy again.'}
      {state.kind === 'generationError' && 'Context generation failed. Nothing was copied.'}
      {state.kind === 'copyError' && `Copy failed for ${relation ? 'relation ' : ''}${name}. Select the generated Markdown below and copy it manually.`}
    </p>
    {state.kind === 'copyError' && <details open><summary>Generated Markdown for manual copy</summary>
      <label>{relation ? 'Relation context' : 'Context'} for {name}<textarea readOnly value={state.markdown} rows={14} onFocus={event => event.currentTarget.select()} /></label>
    </details>}
  </section>;
}
