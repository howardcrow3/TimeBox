import hues from './hues.json';
import type { Item, Repeat, Trial } from './api';

const HOUR = 36e5;
const DAY = 24 * HOUR;

export type View = 'you' | 'working' | 'later' | 'done' | 'connections' | `from:${string}` | `list:${string}`;
export const VIEWS = [
  ['you', 'For you', 'tray'],
  ['working', 'Handed off', 'hand-withdraw'],
  ['later', 'Snoozed', 'timer'],
  ['done', 'Done', 'check-circle'],
] as const;
export const GROUPS = ['Do first', 'This week', 'When you have time'];

/** The services TimeBox knows by name. Tasks from any other service still show, under their own id. */
export const SERVICES: Record<string, { name: string; icon: string; open: string }> = {
  gmail: { name: 'Gmail', icon: 'envelope', open: 'Open in Gmail' },
  claude: { name: 'Claude', icon: 'robot', open: 'Open in Claude' },
};

export const bucket = (i: Item, now: number) =>
  i.state === 'done' ? 'done' : (i.snoozeUntil ?? 0) > now ? 'later' : i.state === 'working' ? 'working' : 'you';

export function group(i: Item, now: number) {
  const left = i.due == null ? Infinity : i.due - now;
  return left < DAY || i.priority === 1 ? 0 : left < 7 * DAY || i.priority === 2 ? 1 : 2;
}

export const from = (i: Item) => (i.project ? `project:${i.project}` : i.kind === 'own' ? 'own' : i.service);

export const origin = (i: Item) => i.project || i.from || SERVICES[i.service]?.name || i.service || 'Added by you';

export const inView = (i: Item, v: View, now: number) =>
  v.startsWith('list:') ? i.list === v.slice(5) && i.state !== 'done' : v.startsWith('from:') ? from(i) === v.slice(5) && i.state !== 'done' : bucket(i, now) === v;

export function sources(items: Item[]): [string, string, string][] {
  const s = new Map<string, [string, string]>();
  for (const i of items) {
    const f = from(i);
    if (i.state === 'done' || f === 'own' || s.has(f)) continue;
    s.set(f, i.project ? [i.project, 'folder'] : [SERVICES[f]?.name ?? f, SERVICES[f]?.icon ?? 'plugs']);
  }
  const services = [...s].map(([k, [name, icon]]) => [k, name, icon] as [string, string, string]);
  // With nothing connected every task is the person's own, so there is nothing to choose between.
  return services.length ? [...services, ['own', 'Added by you', 'user']] : [];
}

export function shown(items: Item[], view: View, search: string, now: number) {
  const q = search.trim().toLowerCase();
  const list = items.filter((i) =>
    q ? [i.title, i.ask, i.from, i.project].join(' ').toLowerCase().includes(q) : inView(i, view, now),
  );
  if (!q && (view === 'done' || view === 'working' || view === 'later'))
    return list.sort((a, b) => (b.doneAt ?? b.activityAt) - (a.doneAt ?? a.activityAt));
  return list.sort(
    (a, b) => group(a, now) - group(b, now) || cmp(a.due ?? Infinity, b.due ?? Infinity) || b.activityAt - a.activityAt,
  );
}
const cmp = (a: number, b: number) => (a === b ? 0 : a < b ? -1 : 1);

export function look(i: Item): [string, number] {
  const known = hues as Record<string, number>;
  const icon = i.icon in known ? i.icon : (SERVICES[i.service]?.icon ?? 'user');
  return [icon, known[icon] ?? 212];
}

export function day(t: number, now: number) {
  const d = new Date(t);
  const n = new Date(now);
  if (d.toDateString() === n.toDateString()) return 'Today';
  return d.toLocaleDateString([], {
    month: 'short',
    day: 'numeric',
    ...(d.getFullYear() !== n.getFullYear() && { year: 'numeric' }),
  });
}
export const full = (t: number, now: number) =>
  `${day(t, now)}, ${new Date(t).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`;
export const soon = (due: number, now: number) => due - now < DAY;
export const REPEATS: [Repeat, string][] = [
  ['daily', 'Every day'],
  ['weekdays', 'Every weekday'],
  ['weekly', 'Every week'],
  ['monthly', 'Every month'],
  ['yearly', 'Every year'],
];

export function dueText({ due, allDay }: Pick<Item, 'due' | 'allDay'>, now: number) {
  if (due == null) return '';
  const tomorrow = day(due, new Date(now).setHours(36)) === 'Today' ? 'Tomorrow' : '';
  if (allDay) {
    if (due < now) return `Was due ${day(due, now)}`;
    return tomorrow || (due - now < 6 * DAY && day(due, now) !== 'Today'
      ? new Date(due).toLocaleDateString([], { weekday: 'long' })
      : day(due, now));
  }
  if (tomorrow) return full(due, now).replace(day(due, now), tomorrow);
  return due < now
    ? `Was due ${full(due, now)}`
    : due - now < 6 * DAY
      ? new Date(due).toLocaleString([], { weekday: 'short', hour: 'numeric', minute: '2-digit' })
      : day(due, now);
}

const two = (n: number) => String(n).padStart(2, '0');
/** What date and time boxes show, and back again. No time means any time that day. */
export function boxes({ due, allDay }: Pick<Item, 'due' | 'allDay'>): [string, string] {
  if (due == null) return ['', ''];
  const d = new Date(due);
  return [
    `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`,
    allDay ? '' : `${two(d.getHours())}:${two(d.getMinutes())}`,
  ];
}
export function dueFrom(date: string, time: string): Pick<Item, 'due' | 'allDay'> {
  const due = date ? new Date(`${date}T${time || '23:59:59.999'}`).getTime() : NaN;
  return Number.isNaN(due) ? { due: null, allDay: false } : { due, allDay: !time };
}

/** 8 in the morning, some days from now. */
export function morning(days: number, now: number) {
  const d = new Date(now);
  d.setDate(d.getDate() + days);
  return d.setHours(8, 0, 0, 0);
}

/** What was typed, with what was said after it. */
/** Nothing to buy yet, so it only says where the person stands. */
export const trialText = ({ daysLeft, ended }: Trial) => (ended ? 'Trial ended' : `Trial · ${daysLeft} ${daysLeft === 1 ? 'day' : 'days'} left`);
export const joined = (typed: string, said: string) => (typed && !/\s$/.test(typed) ? `${typed} ${said}` : typed + said);
