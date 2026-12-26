// Offline, anonymous post-scoring only. No answers, participant names or contact details.
import { readFileSync } from 'node:fs';
import { isDeepStrictEqual } from 'node:util';

const product = 'db299f060741815eb8048e3d9c7a294a1a22c3d4';
const ids = ['P01', 'P02', 'P03', 'P04', 'P05', 'P06'];
const common = ['Q1', 'Q2', 'Q3'];
const milliseconds = seconds => Math.round(seconds * 1000);

function check(condition, message) {
  if (!condition) throw new Error(message);
}

export function roster() {
  return ids.map(id => ({ id, eligibleAndConsented: false, nestYears: null, handovers: null, tsYears: null }));
}

export function assign(people) {
  check(Array.isArray(people) && isDeepStrictEqual(people.map(p => p.id).sort(), ids), 'Expected exactly P01–P06');
  for (const p of people) {
    check(p.eligibleAndConsented === true && Number.isFinite(p.nestYears) && p.nestYears >= 0
      && Number.isSafeInteger(p.handovers) && p.handovers >= 0 && Number.isFinite(p.tsYears) && p.tsYears >= 1,
    `Check eligibility, consent and experience for ${p.id}`);
  }
  const sorted = people.toSorted((a, b) => a.nestYears - b.nestYears || a.handovers - b.handovers
    || a.tsYears - b.tsYears || ids.indexOf(a.id) - ids.indexOf(b.id));
  const slots = [];
  for (let i = 0; i < 3; i++) {
    const order = [...common.slice(i), ...common.slice(0, i)];
    const pair = sorted.slice(i * 2, i * 2 + 2).map(p => p.id).sort();
    for (const [position, id] of pair.entries()) {
      const canvas = position === i % 2;
      slots.push({ id, pair: i + 1, mode: canvas ? 'canvas' : 'source',
        tasks: (canvas ? [...order, 'U1', 'U2'] : order).map(question => ({
          question, outcome: 'pending', points: null, seconds: null, critical: null,
          ...(question === 'U2' ? { copy: null } : {}),
        })) });
    }
  }
  return { product, slots };
}

export function score(people, record) {
  const expected = assign(people);
  check(record.product === product && Array.isArray(record.slots) && record.slots.length === 6, 'Wrong product or slot count');
  const groups = { canvas: { points: 0, fullMarks: 0 }, source: { points: 0, fullMarks: 0 } };
  const results = [];
  let pending = 0, missing = 0;
  for (const [i, { id, pair, mode, tasks }] of record.slots.entries()) {
    const assigned = expected.slots[i];
    check(id === assigned.id && pair === assigned.pair && mode === assigned.mode && Array.isArray(tasks)
      && isDeepStrictEqual(tasks.map(t => t.question), assigned.tasks.map(t => t.question)), 'Assignment or question order changed');
    const times = [];
    let points = 0, specific = 0, criticalErrors = 0, copy;
    for (const [j, t] of tasks.entries()) {
      const { question, outcome, seconds, critical } = t;
      const label = `${id} ${question}`;
      const blank = assigned.tasks[j];
      check(isDeepStrictEqual(Object.keys(t).sort(), Object.keys(blank).sort()), label + ': unexpected or missing fields');
      if (outcome === 'pending' || outcome === 'missing') {
        check(isDeepStrictEqual(t, { ...blank, outcome }), label + ': blank slots cannot include results');
        if (outcome === 'pending') pending++; else missing++;
        continue;
      }
      check(['answered', 'assisted', 'timeout', 'interrupted'].includes(outcome)
        && Number.isFinite(seconds) && seconds >= 0 && seconds <= 300 && milliseconds(seconds) / 1000 === seconds
        && (outcome !== 'timeout' || seconds === 300)
        && Number.isInteger(t.points) && t.points >= 0 && t.points <= 3 && typeof critical === 'boolean'
        && (!critical || t.points === 0), label + ': invalid response');
      if (outcome === 'interrupted') missing++;
      if (critical) criticalErrors++;
      const converted = t.points === 3 && outcome === 'answered' && !critical ? seconds : 300;
      times.push({ question, outcome, seconds, converted, points: t.points, critical });
      if (question === 'U2') {
        check(['auto', 'manual', 'assisted', 'none'].includes(t.copy), label + ': missing copy method');
        copy = t.copy;
      }
      if (common.includes(question)) {
        points += t.points;
        groups[mode].points += t.points;
        if (t.points === 3) groups[mode].fullMarks++;
      } else specific += t.points;
    }
    results.push({ id, pair, mode, points, specific, criticalErrors, copy, times });
  }
  const counts = { assigned: 24, pending, missing };
  if (pending === 24) return { status: 'NOT_RUN', ...counts };
  const summary = { ...counts, groups, results };
  if (missing || pending) return { status: 'NOT_ASSESSABLE', ...summary };
  const pairs = [];
  for (let i = 1; i <= 3; i++) {
    // Subtract integer durations before division so 92 s -> 78.2 s is exactly the 15% cutoff.
    const totalMs = mode => results.find(r => r.pair === i && r.mode === mode).times.slice(0, 3)
      .reduce((total, t) => total + milliseconds(t.converted), 0);
    const canvasMs = totalMs('canvas'), sourceMs = totalMs('source');
    if (!sourceMs) return { status: 'NOT_ASSESSABLE', reason: 'Zero source time', ...summary };
    pairs.push({ pair: i, canvas: canvasMs / 1000, source: sourceMs / 1000, saving: (sourceMs - canvasMs) / sourceMs });
  }
  const median = pairs.map(p => p.saving).sort((a, b) => a - b)[1];
  const canvas = results.filter(r => r.mode === 'canvas');
  const criteria = {
    common: canvas.every(r => r.points >= 8),
    specific: canvas.every(r => r.specific >= 5),
    independentCopy: canvas.every(r => ['auto', 'manual'].includes(r.copy) && r.times.at(-1).outcome !== 'assisted'),
    noCriticalError: canvas.every(r => r.criticalErrors === 0),
    accuracy: groups.canvas.points >= groups.source.points && groups.canvas.fullMarks >= groups.source.fullMarks,
    speed: median >= 0.15,
  };
  return { status: Object.values(criteria).every(Boolean) ? 'CRITERIA_MET' : 'CRITERIA_NOT_MET', ...summary, pairs, median, criteria };
}

if (import.meta.main) {
  const [action, ...paths] = process.argv.slice(2);
  const read = file => JSON.parse(readFileSync(file, 'utf8'));
  let result;
  if (action === 'roster' && paths.length === 0) result = roster();
  else if (action === 'assign' && paths.length === 1) result = assign(read(paths[0]));
  else if (action === 'score' && paths.length === 2) result = score(read(paths[0]), read(paths[1]));
  else throw new Error('Use roster, assign PEOPLE.json, or score PEOPLE.json RESULTS.json');
  console.log(JSON.stringify(result, null, 2));
}
