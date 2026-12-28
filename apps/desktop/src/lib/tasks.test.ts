import { describe, expect, it } from 'vitest';
import type { Item } from './api';
import { boxes, bucket, dueFrom, dueText, group, look, morning, shown, sources, trialText } from './tasks';

const NOW = new Date(2026, 0, 15, 12).getTime();
const HOUR = 36e5;
const item = (o: Partial<Item>): Item => ({
  id: 'x', title: 'T', ask: '', kind: 'own', service: '', reference: '', project: '', from: '', url: '', icon: '', state: 'open',
  priority: 3, due: null, allDay: false, repeat: null, list: null, steps: [], snoozeUntil: null, options: [], draft: null, createdAt: 0, activityAt: 0, doneAt: null, shared: false, ...o,
});

describe('where a task shows', () => {
  it('hides a snoozed task until its time, then brings it back', () => {
    const i = item({ snoozeUntil: NOW + 1 });
    expect(bucket(i, NOW)).toBe('later');
    expect(bucket(i, NOW + 1)).toBe('you');
  });
  it('keeps a finished task under Done even when it was snoozed', () => {
    expect(bucket(item({ state: 'done', snoozeUntil: NOW + 1 }), NOW)).toBe('done');
  });
  it('puts due today and overdue first', () => {
    expect(group(item({ due: NOW + HOUR }), NOW)).toBe(0);
    expect(group(item({ due: NOW - HOUR }), NOW)).toBe(0);
    expect(group(item({ due: NOW + 72 * HOUR }), NOW)).toBe(1);
    expect(group(item({}), NOW)).toBe(2);
  });
  it('sorts by urgency, then due time, then newest', () => {
    const list = [
      item({ id: 'old', activityAt: 1 }), item({ id: 'new', activityAt: 2 }),
      item({ id: 'later', due: NOW + 9 * HOUR }), item({ id: 'soon', due: NOW + HOUR }),
    ];
    expect(shown(list, 'you', '', NOW).map((i) => i.id)).toEqual(['soon', 'later', 'new', 'old']);
  });
  it('searches everything, finished tasks too', () => {
    const list = [item({ id: 'a', from: 'KEH Camera', state: 'done' }), item({ id: 'b' })];
    expect(shown(list, 'you', ' keh ', NOW).map((i) => i.id)).toEqual(['a']);
  });
});

it('lists each place tasks came from once, and unknown services by their id', () => {
  const list = [
    item({ kind: 'mail', service: 'gmail' }), item({ kind: 'mail', service: 'gmail' }),
    item({ kind: 'ai', service: 'claude', project: 'Site' }), item({ kind: 'ai', service: 'other-ai' }),
  ];
  expect(sources(list).map((s) => s[1])).toEqual(['Gmail', 'Site', 'other-ai', 'Added by you']);
});

it('falls back to the service icon when a connector names one that does not exist', () => {
  expect(look(item({ icon: 'nonsense', service: 'gmail' }))[0]).toBe('envelope');
});

it('snoozes to 8 in the morning', () => {
  const d = new Date(morning(1, NOW));
  expect([d.getDate(), d.getHours(), d.getMinutes()]).toEqual([16, 8, 0]);
});

it('shows no sources while nothing is connected', () => {
  expect(sources([item({}), item({})])).toEqual([]);
});

it('keeps a date and time through the boxes', () => {
  for (const [date, time] of [['2026-02-28', ''], ['2026-12-31', '09:05']] as const)
    expect(boxes(dueFrom(date, time))).toEqual([date, time]);
  expect(dueFrom('', '09:05')).toEqual({ due: null, allDay: false });
});

it('names the due day', () => {
  const on = (d: string, t = '') => dueText(dueFrom(d, t), NOW);
  expect(on('2026-01-15')).toBe('Today');
  expect(on('2026-01-16')).toBe('Tomorrow');
  expect(on('2026-01-16', '09:00')).toBe('Tomorrow, 9:00 AM');
  expect(on('2026-01-17')).toBe('Saturday');
  expect(on('2026-01-14')).toBe('Was due Jan 14');
});

it('says how much of the trial is left', () => {
  expect(trialText({ daysLeft: 14, ended: false })).toBe('Trial · 14 days left');
  expect(trialText({ daysLeft: 1, ended: false })).toBe('Trial · 1 day left');
  expect(trialText({ daysLeft: 0, ended: true })).toBe('Trial ended');
});
