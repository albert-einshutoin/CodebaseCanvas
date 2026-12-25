import type { GraphMetadata } from './graph';
import { createContext, useMemo, useContext, useEffect, useRef, useState, type ReactNode } from 'react';

export type SourceTarget = { file: string; line?: number; endLine?: number };
type Preview = SourceTarget & { id: number; status: 'ready' | 'line_missing'; startLine: number; lines: string[]; truncated: boolean; changed: boolean; sha256: string };
type Inspection = { target: SourceTarget; label: string; result?: Preview; error?: string; launch?: string };
const token = (() => {
  const value = typeof location !== 'undefined' && location.hostname === '127.0.0.1' ? /^#local-source=([a-f0-9]{64})$/.exec(location.hash)?.[1] : undefined;
  if (value) history.replaceState(null, '', location.pathname + location.search);
  return value;
})();
const clientId = token ? crypto.randomUUID() : '';
let apiSequence = 0;
const SourceContext = createContext<((target: SourceTarget, label: string, trigger: HTMLButtonElement) => void) | null>(null);
const messages: Record<string, string> = {
  not_authorized: 'Local repository permission is absent or expired. Allow it again.',
  missing: 'This file is missing or has been deleted.',
  line_absent: 'The recorded line or end line is absent in the current file. No other line was substituted.',
  invalid_target: 'This source path or range is unsupported or unsafe.',
  unsafe_or_unreadable_path: 'Symlink or unreadable path rejected. No alternate file was opened.',
  root_changed: 'The authorized repository root changed. Stop and restart the helper.',
  oversize: 'File exceeds the 1 MiB read limit.',
  preview_oversize: 'The selected preview exceeds the 64 KiB limit.',
  invalid_encoding: 'Source is not valid UTF-8 text or contains NUL bytes.',
  changed_during_read: 'Source changed during reading. Read it again.',
  source_changed_reload: 'Source changed after this preview. Read it again before opening Cursor.',
  cursor_unavailable: 'Cursor is unavailable. Source preview remains usable.',
  cursor_launch_failed: 'Cursor launch command failed. Preview remains available.',
  cursor_launch_timeout: 'Cursor launch command timed out. Verify Cursor before retrying.',
  cursor_not_running: 'Cursor exited or did not start. Preview remains available.',
  cursor_state_unknown: 'Cursor running state could not be verified.',
  invalid_preview: 'This preview is no longer current. Read it again.',
  session_in_use: 'Another tab is using this helper. Close it or wait 30 seconds, then allow this tab.',
  session_not_owner: 'This tab no longer owns the helper session. Allow the repository again.',
  stale_request: 'A newer operation superseded this request. Allow or read again explicitly.',
  network_error: 'Local helper is unavailable. Restart it to allow local source access.',
  request_rejected: 'The helper rejected this page session. Close this tab, open the current terminal session URL in a new tab, choose the graph and allow again.',
};

export function SourceLocation({ value, label }: { value: { file?: string; line?: number; endLine?: number }; label: string }) {
  const inspect = useContext(SourceContext);
  if (!value.file || !inspect) return null;
  return <button type="button" className="source-action" onClick={event => inspect({ file: value.file!, line: value.line, endLine: value.endLine }, label, event.currentTarget)}>Preview source · {label}</button>;
}

export function SourceAccess({ children, selectionKey, metadata, demo, onReturn }: { children: ReactNode; selectionKey: string; metadata: GraphMetadata; demo: boolean; onReturn: () => void }) {
  const [permission, setPermission] = useState<{ rootLabel: string; cursorAvailable: boolean; cursorProfile: 'isolated' | 'default' } | null>(null);
  const [accessError, setAccessError] = useState('');
  const [inspection, setInspection] = useState<Inspection | null>(null);
  const inspectionRef = useRef<Inspection | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const trigger = useRef<HTMLButtonElement | null>(null);
  const requestId = useRef(0);
  const pending = useRef<AbortController | null>(null);
  const alive = useRef(true);
  const accessSequence = useRef(0);
  function update(value: Inspection | null) { inspectionRef.current = value; setInspection(value); }
  async function api(action: string, body: object, signal?: AbortSignal) {
    if (!token) throw new Error('network_error');
    let response: Response;
    try { response = await fetch(`/local-source/${action}`, { method: 'POST', headers: { 'Content-Type': 'application/json', Authorization: token, 'X-Local-Source-Sequence': String(++apiSequence), 'X-Local-Source-Client': clientId }, body: JSON.stringify(body), signal, cache: 'no-store', keepalive: action === 'revoke' }); }
    catch (error) { if (signal?.aborted) throw error; throw new Error('network_error'); }
    const result = await response.json();
    if (!response.ok || result.error) throw new Error(typeof result.error === 'string' ? result.error : 'network_error');
    return result;
  }
  function cancelRead() { ++requestId.current; pending.current?.abort(); pending.current = null; }
  function close(restore = true) {
    cancelRead(); update(null); dialog.current?.close();
    if (restore && trigger.current?.isConnected) trigger.current.focus({ preventScroll: true });
  }
  async function revoke() {
    const sequence = ++accessSequence.current; close(false); setPermission(null); setAccessError('Revoking local permission…');
    try { await api('revoke', {}); if (alive.current && sequence === accessSequence.current) setAccessError('Permission revoked.'); }
    catch { if (alive.current && sequence === accessSequence.current) setAccessError('Preview closed. Helper revocation was not confirmed. Stop the helper or wait 30 seconds for permission to expire.'); }
  }
  useEffect(() => { close(false); }, [selectionKey]);
  useEffect(() => {
    alive.current = true;
    const end = () => { ++accessSequence.current; cancelRead(); void api('revoke', {}).catch(() => {}); };
    window.addEventListener('pagehide', end);
    return () => { alive.current = false; end(); window.removeEventListener('pagehide', end); };
  }, []);
  useEffect(() => {
    if (!permission) return;
    const sequence = accessSequence.current;
    const timer = window.setInterval(() => { if (!alive.current || sequence !== accessSequence.current) return; void api('keepalive', {}).catch(error => { if (!alive.current || sequence !== accessSequence.current) return; close(false); setPermission(null); setAccessError(messages[error.message] ?? error.message); }); }, 10_000);
    return () => clearInterval(timer);
  }, [permission]);
  useEffect(() => { if (inspection && !dialog.current?.open) dialog.current?.showModal(); }, [inspection]);
  async function allow() {
    setAccessError(''); const sequence = ++accessSequence.current;
    try {
      const result = await api('allow', {});
      if (alive.current && sequence === accessSequence.current) { setPermission({ rootLabel: result.rootLabel, cursorAvailable: result.cursorAvailable, cursorProfile: result.cursorProfile }); close(false); }
    } catch (error) { if (alive.current && sequence === accessSequence.current) setAccessError(messages[(error as Error).message] ?? (error as Error).message); }
  }
  async function read(target: SourceTarget, label: string, sourceTrigger?: HTMLButtonElement) {
    cancelRead(); const sequence = requestId.current;
    if (sourceTrigger) trigger.current = sourceTrigger;
    const current: Inspection = { target, label };
    update(current);
    if (!permission) { update({ ...current, error: messages.not_authorized }); return; }
    const controller = new AbortController(); pending.current = controller;
    try {
      const result: Preview = await api('read', target, controller.signal);
      if (alive.current && sequence === requestId.current) update({ ...current, result });
    } catch (error) {
      if (alive.current && sequence === requestId.current && !controller.signal.aborted) update({ ...current, error: messages[(error as Error).message] ?? (error as Error).message });
    }
  }
  async function open() {
    const current = inspectionRef.current; if (!current?.result) return;
    const sequence = requestId.current;
    try { await api('open', { id: current.result.id }); if (alive.current && sequence === requestId.current) update({ ...current, launch: 'Cursor launch requested at this file and recorded line. Verify the position in Cursor.' }); }
    catch (error) { if (alive.current && sequence === requestId.current) update({ ...current, launch: messages[(error as Error).message] ?? (error as Error).message }); }
  }
  const hashes = useMemo(() => new Map(metadata.sourceIndex?.files.map(f => [f.file, f.sha256])), [metadata]);
  const expected = inspection && hashes.get(inspection.target.file);
  const mismatch = !!expected && !!inspection?.result && expected !== inspection.result.sha256;
  if (demo) return <>{children}</>;
  return <SourceContext.Provider value={(target, label, sourceTrigger) => { void read(target, label, sourceTrigger); }}>
    <section className="source-access" aria-label="Local source permission">
      <details><summary>Local source / Cursor · {permission ? `Allowed: ${permission.rootLabel}` : 'not authorized'}</summary>
        <p>Only the repository explicitly selected when starting the local helper can be read. Source stays local and permission lasts for this tab session.</p>
        {token ? <button type="button" onClick={() => void allow()}>Allow selected local repository</button> : <p>Local helper is not connected. From the CodebaseCanvas checkout, build with <code>pnpm web:build</code>, then start <code>cargo run --locked -p codebasecanvas-analyzer --bin local-source -- --root "&lt;absolute repository path&gt;" --assets apps/web/dist --port 5204</code> and open its terminal session URL in a new tab. After a page reload, close this tab and reopen that session URL in a new tab. Static Canvas and Context remain available.</p>}
        <p>Check the root printed in that terminal before allowing access. Graph / repository identity is not verified. After restarting the helper, close the old tab, open its new session URL in a new tab and allow again. Keep session URLs out of graphs, Context and shared notes.</p>
        {permission && metadata.rootName && permission.rootLabel !== metadata.rootName &&
          <p className="partial">Different root names: snapshot {metadata.rootName}, selected {permission.rootLabel}. Check the project before continuing.</p>}
        {permission && <><button type="button" onClick={() => void revoke()}>Revoke local source access</button><p>Cursor: {permission.cursorAvailable ? 'available' : 'unavailable; preview still works'}</p><p>Cursor profile: {permission.cursorProfile === 'isolated' ? 'explicit isolated evaluation profile; extensions disabled' : 'default profile'}</p></>}
        {accessError && <p role="status">{accessError}</p>}
      </details>
    </section>
    {children}
    <dialog ref={dialog} className="source-preview" aria-label="Local source preview" onCancel={event => { event.preventDefault(); close(); }}>
      {inspection && <>
        <div className="source-preview-actions"><button type="button" autoFocus onClick={() => close()}>Close source preview</button><button type="button" onClick={() => { close(false); onReturn(); }}>Return to diagram</button></div>
        <h2>{inspection.label}</h2><p><code>{inspection.target.file}</code> · Recorded target: {inspection.target.line ?? 'line not recorded'}{inspection.target.endLine !== undefined && `–${inspection.target.endLine}`}</p>
        <p>Snapshot analyzed at: {metadata.analyzedAt}. File comparison does not establish repository identity.</p>
        {inspection.result && (!expected ? <p>Current source / snapshot match is unverified. No fingerprint recorded for this file.</p>
          : mismatch ? <p className="partial" role="alert">Source differs from the snapshot. Recorded lines may be stale. Check the root and analyze again.</p>
          : <p>File matches the snapshot fingerprint (SHA-256).</p>)}
        {!inspection.result && !inspection.error && <p role="status">Reading only the selected source file…</p>}
        {inspection.error && <p role="alert">{inspection.error}</p>}
        {inspection.result && <>
          {inspection.result.changed && <p role="status">Current source changed since the previous preview.</p>}
          {inspection.result.status === 'line_missing' ? <p>Line is not recorded. No source lines were substituted. Cursor can open the file only.</p> : <>
            <p>Showing current lines {inspection.result.startLine}–{inspection.result.startLine + inspection.result.lines.length - 1}. {inspection.target.endLine === undefined ? 'End line not recorded; showing bounded context around the start line.' : 'Recorded range is highlighted.'} {inspection.result.truncated && 'The recorded range is truncated to the preview limit.'}</p>
            <ol className="source-lines" start={inspection.result.startLine}>{inspection.result.lines.map((text, i) => { const line = inspection.result!.startLine + i; return <li key={line} className={line >= inspection.target.line! && line <= (inspection.target.endLine ?? inspection.target.line!) ? 'source-target-line' : undefined}><code>{text || ' '}</code></li>; })}</ol>
          </>}
          <button type="button" disabled={!permission?.cursorAvailable || mismatch} onClick={() => void open()}>{inspection.target.line === undefined ? 'Open file in Cursor (no line recorded)' : `Open in Cursor at line ${inspection.target.line}`}</button>
        </>}
        <button type="button" onClick={() => void read(inspection.target, inspection.label)}>Read current source again</button>
        {inspection.launch && <p role="status">{inspection.launch}</p>}
      </>}
    </dialog>
  </SourceContext.Provider>;
}
