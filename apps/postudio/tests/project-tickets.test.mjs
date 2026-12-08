import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'vite';

const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'error' });
const t = await vite.ssrLoadModule('/src/lib/project-tickets.ts');
const ticket = (id, status, extra = {}) => ({ id, seq: Number(id.slice(2)), title: id, body: '', kind: 'read', status, due: null, sprintId: null, claimId: null, checklist: [], evidenceIds: [], chatIds: [], createdAt: 0, updatedAt: 0, doneAt: null, version: 1, ...extra });

test('date arithmetic stays on calendar days across months, years and leap days', () => {
	assert.equal(t.addDays('2026-12-31', 1), '2027-01-01');
	assert.equal(t.addDays('2027-03-01', -1), '2027-02-28');
	assert.equal(t.addDays('2028-02-28', 2), '2028-03-01');
	assert.equal(t.daysBetween('2026-12-15', '2026-12-28'), 13);
	assert.equal(t.weekday('2026-12-21'), 0, '2026-12-21 is a Monday');
	assert.equal(t.mondayOf('2026-12-27'), '2026-12-21');
	assert.equal(t.parseDate('2026-02-30'), null);
	assert.equal(t.todayLocal(new Date(2026, 11, 8)), '2026-12-08');
});

test('due dates are classified and labelled relative to today', () => {
	const today = '2026-12-18';
	assert.equal(t.dueState('2026-12-17', 'doing', today), 'late');
	assert.equal(t.dueState('2026-12-18', 'doing', today), 'today');
	assert.equal(t.dueState('2026-12-21', 'doing', today), 'soon');
	assert.equal(t.dueState('2026-12-22', 'todo', today), 'later');
	assert.equal(t.dueState('2026-12-01', 'done', today), 'done');
	assert.equal(t.dueState(null, 'todo', today), 'none');
	assert.equal(t.dueLabel('2026-12-17', 'todo', today), '지남 12/17');
	assert.equal(t.dueLabel('2026-12-18', 'todo', today), '오늘');
});

test('a move is shown before the server answers, in the same order the server will use', () => {
	const board = [ticket('T-1', 'todo'), ticket('T-2', 'todo'), ticket('T-3', 'doing'), ticket('T-4', 'done')];
	const ids = (list) => list.map((x) => `${x.id}:${x.status}`).join(' ');
	assert.equal(ids(t.applyMove(board, 'T-2', 'todo', 'T-1')), 'T-2:todo T-1:todo T-3:doing T-4:done');
	assert.equal(ids(t.applyMove(board, 'T-1', 'doing')), 'T-2:todo T-3:doing T-1:doing T-4:done', 'no neighbour = end of the column');
	assert.equal(ids(t.applyMove(board, 'T-1', 'review')), 'T-2:todo T-3:doing T-1:review T-4:done', 'an empty column slots in by status order');
	assert.equal(t.applyMove(board, 'T-9', 'done'), board);
});

test('sprints: current, overdue, progress and the next default', () => {
	const sprints = [{ id: 'a', name: '스프린트 1', start: '2026-12-01', end: '2026-12-14', goal: '', closedAt: 1, version: 1 }, { id: 'b', name: '스프린트 2', start: '2026-12-15', end: '2026-12-28', goal: '', closedAt: null, version: 1 }];
	assert.equal(t.currentSprint(sprints, '2026-12-18').id, 'b');
	assert.equal(t.currentSprint(sprints, '2026-12-29'), null);
	assert.equal(t.overdueSprint(sprints, '2026-12-29').id, 'b');
	assert.deepEqual(t.sprintProgress([ticket('T-1', 'done', { sprintId: 'b' }), ticket('T-2', 'todo', { sprintId: 'b' }), ticket('T-3', 'done')], 'b'), { done: 1, total: 2 });
	assert.deepEqual(t.nextSprintDraft(sprints, '2026-12-18'), { name: '스프린트 3', start: '2026-12-29', end: '2027-01-11' });
});

test('calendar grids start on Monday and months cover every day', () => {
	const grid = t.weeksGrid('2026-12-14', 2);
	assert.equal(grid.length, 2);
	assert.equal(grid[0][0], '2026-12-14');
	assert.equal(grid[1][6], '2026-12-27');
	const month = t.monthWeeks('2026-12-08');
	assert.equal(month.start, '2026-11-30');
	assert.equal(month.weeks, 5);
});
await vite.close();
