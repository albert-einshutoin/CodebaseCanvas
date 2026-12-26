import { test } from 'node:test';
import assert from 'node:assert/strict';
import { assign, roster, score } from './issue56-score.mjs';

const people = roster().map(p => ({ ...p, eligibleAndConsented: true, nestYears: 1, handovers: 2, tsYears: 3 }));

function complete() {
  const run = assign(people);
  for (const slot of run.slots) for (const task of slot.tasks) {
    Object.assign(task, { outcome: 'answered', critical: false, points: 3, seconds: slot.mode === 'canvas' ? 85 : 100 });
    if (task.question === 'U2') task.copy = 'manual';
  }
  return run;
}

test('only six eligible, consenting participants can be paired before responses', () => {
  assert.throws(() => assign(roster()));
  assert.throws(() => assign(people.slice(1)));
  assert.throws(() => assign([...people.slice(1), people[1]]));
  assert.throws(() => assign(people.with(0, { ...people[0], tsYears: 0.9 })));
  const ranked = people.with(0, { ...people[0], handovers: 5 }).with(3, { ...people[3], nestYears: 0 });
  const { slots } = assign(ranked);
  assert.deepEqual(slots.map(s => s.id), ['P02', 'P04', 'P03', 'P05', 'P01', 'P06']);
  assert.deepEqual(slots.filter(s => s.mode === 'canvas').map(s => s.id), ['P02', 'P05', 'P01']);
  assert.deepEqual(slots.map(s => s.tasks[0].question), ['Q1', 'Q1', 'Q2', 'Q2', 'Q3', 'Q3']);
});

test('no result for unmeasured, incomplete, withdrawn, interrupted or undefined comparisons', () => {
  const run = assign(people);
  assert.equal(score(people, run).status, 'NOT_RUN');
  run.slots[0].tasks[0].outcome = 'missing';
  assert.equal(score(people, run).status, 'NOT_ASSESSABLE');
  const interrupted = complete();
  interrupted.slots[0].tasks[3].outcome = 'interrupted';
  assert.equal(score(people, interrupted).status, 'NOT_ASSESSABLE');
  const zero = complete();
  zero.slots[1].tasks.forEach(t => t.seconds = 0);
  assert.equal(score(people, zero).status, 'NOT_ASSESSABLE');
});

test('median of paired common totals, independent manual copy, inclusive 15% threshold', () => {
  const run = complete();
  run.slots[0].tasks[0].seconds = 280;
  const result = score(people, run);
  assert.equal(result.status, 'CRITERIA_MET');
  assert.equal(result.median, 0.15);
  assert.equal(result.groups.canvas.fullMarks, 9);
  assert.equal(result.groups.source.points, 27);
  run.slots[3].tasks[0].seconds++;
  assert.equal(score(people, run).criteria.speed, false);
});

test('failed or assisted responses cost 300s and correct totals cannot offset a failed criterion', () => {
  const run = complete();
  Object.assign(run.slots[0].tasks[0], { points: 2 });
  Object.assign(run.slots[0].tasks[1], { outcome: 'assisted' });
  Object.assign(run.slots[0].tasks[2], { outcome: 'timeout', seconds: 300 });
  Object.assign(run.slots[3].tasks[3], { points: 0, critical: true });
  run.slots[4].tasks[4].copy = 'assisted';
  const result = score(people, run);
  assert.equal(result.status, 'CRITERIA_NOT_MET');
  assert.equal(result.pairs[0].canvas, 900);
  assert.deepEqual(result.criteria, { common: true, specific: false, independentCopy: false, noCriticalError: false, accuracy: false, speed: true });
});

test('invalid input, reassignment and omitted tasks are errors', () => {
  for (const change of [
    r => r.product = 'different', r => r.slots.reverse(), r => r.slots[0].tasks.pop(),
    r => r.slots[0].tasks[0].seconds = 301, r => r.slots[0].tasks[0].critical = true,
    r => r.slots[0].tasks[0].outcome = 'timeout', r => r.slots[0].tasks[4].copy = null,
  ]) {
    const run = complete();
    change(run);
    assert.throws(() => score(people, run));
  }
});

test('copying independently before timing out on explanation still counts, with partial points', () => {
  const run = complete();
  Object.assign(run.slots[0].tasks[4], { outcome: 'timeout', seconds: 300, points: 2, copy: 'manual' });
  assert.equal(score(people, run).status, 'CRITERIA_MET');
  run.slots[0].tasks[4].copy = 'none';
  assert.equal(score(people, run).criteria.independentCopy, false);
});

test('the 15% boundary is inclusive at millisecond precision', () => {
  const run = complete();
  for (const slot of run.slots) {
    const seconds = slot.mode === 'canvas' ? [26, 26, 26.2] : [30, 30, 32];
    seconds.forEach((value, i) => slot.tasks[i].seconds = value);
  }
  assert.equal(score(people, run).median, 0.15);
  assert.equal(score(people, run).criteria.speed, true);
  for (const slot of run.slots.filter(s => s.mode === 'canvas')) slot.tasks[2].seconds = 26.201;
  assert.equal(score(people, run).criteria.speed, false);
  run.slots[0].tasks[2].seconds = 26.2001;
  assert.throws(() => score(people, run));
});
