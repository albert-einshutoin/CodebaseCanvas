import { useState } from 'react';
import type { GraphNode, SystemGraph } from './graph';
import { nodeDetails } from './nodeDetails';
import { Investigation } from './Investigation';

// Literal mentions only. No ranking, fuzzy resolution or interpretation of instructions.
export function mentions(graph: SystemGraph, text: string) {
  const terms = new Set<string>();
  const symbol = (n: GraphNode) => n.kind === 'method' ? n.qualifiedName ?? n.name : n.name;
  const names = new Set(graph.nodes.map(symbol));
  function record(word: string) {
    // Keep complete names (including Japanese declarations) ahead of segmentation.
    while (word && !names.has(word)) {
      const split = /^([\x20-\x7e]+?)(から|[のをがはにでとへもや、。！？])(.*)$/u.exec(word);
      if (!split || !names.has(split[1])) return;
      terms.add(split[1]);
      if (!['と', 'や'].includes(split[2])) return;
      word = split[3];
    }
    if (word) terms.add(word);
  }
  // A comma, semicolon or parenthesis can be part of a valid route.
  const quotes: Record<string, string> = { '"': '"', "'": "'", '`': '`', '「': '」', '『': '』' };
  const token = /\b(?:GET|POST|DELETE|PUT|PATCH)[ \t]+\/\S*|[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*(?:\.[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*)*/gu;
  let match;
  while ((match = token.exec(text))) {
    let start = match.index;
    while (start > 0 && /\s/u.test(text[start - 1])) start--;
    const close = quotes[text[start - 1]];
    const end = close && match[0].includes('/') ? match[0].indexOf(close) : -1;
    // The next symbol can follow the closing quote without a space.
    if (end >= 0) token.lastIndex = match.index + end + 1;
    const term = (end < 0 ? match[0] : match[0].slice(0, end)).replace(/[ \t]+/, ' ');
    if (close) terms.add(term);
    else {
      // Let the tokenizer consume the second verb with its own path.
      const next = /[とや](GET|POST|DELETE|PUT|PATCH)$/u.exec(term);
      if (next && !names.has(term)) token.lastIndex -= next[1].length;
      record(term);
    }
  }
  return graph.nodes.filter(n => n.kind !== 'external_dependency'
    && (terms.has(symbol(n))));
}

export function TaskLookup({ graph, select }: { graph: SystemGraph; select: (node: GraphNode) => void }) {
  const [matches, setMatches] = useState<GraphNode[]>();
  return <details className="task-lookup">
    <summary>Find symbols in a question</summary>
    <p>Paste text with exact class names, qualified methods or routes such as GET /users. Japanese questions such as AuthServiceとUsersServiceの依存は？ are supported. Matches stay in this tab. Duplicate names are shown separately.</p>
    <form onSubmit={event => {
      event.preventDefault();
      const value = new FormData(event.currentTarget).get('question');
      if (typeof value === 'string') setMatches(mentions(graph, value));
    }}>
      <textarea name="question" aria-label="Question or issue text" rows={3} maxLength={4000} required
        autoComplete="off" spellCheck={false} onChange={() => setMatches(undefined)} />
      <button type="submit">Find static evidence</button>
      <button type="reset" onClick={() => setMatches(undefined)}>Clear text</button>
    </form>
    {matches && <section aria-label="Question evidence">
      <p role="status">{matches.length} exact matches{matches.length > 6 ? ' · first 6 shown, narrow the text' : ''}</p>
      {matches.length === 0 && <p>Unknown in this snapshot. Try a declared name or a quoted route without a query string, then check the analysis warnings.</p>}
      {matches.length > 0 && <p>To copy, open a match with Inspect first. Choose Copy Context in Node details.</p>}
      <div className="task-matches">{matches.slice(0, 6).map(node => {
        const d = nodeDetails(graph, node.id)!;
        return <article key={node.id}>
          <button type="button" onClick={() => select(node)}>Inspect {node.qualifiedName ?? node.name} [{node.kind}]</button>
          <p>{node.file}{node.line && ':' + node.line}</p>
          <Investigation graph={graph} details={d} />
        </article>;
      })}</div>
    </section>}
  </details>;
}
