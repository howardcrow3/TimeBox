import { invoke as call } from '@tauri-apps/api/core';

/** What fails goes into TimeBox's log (problems.rs), and still to whoever asked. */
const invoke = <T>(what: string, args?: Record<string, unknown>) =>
  call<T>(what, args).catch((said: unknown) => {
    void call('problem', { what, said: String(said) }).catch(() => {});
    throw said;
  });

export type Entry = { id: string; at: number; who: 'you' | 'ai' | 'other'; name: string; text: string; imported: boolean };
export type Ai = { unavailable: string; on: boolean; here: boolean; getting: boolean; gotBytes: number; sizeBytes: number; problem: string };
export type Recipients = { to: { name: string; address: string }[]; from: string; allowed: boolean };
/** Whether each of Claude's apps uses TimeBox, or null when it is not on this computer. */
export type Claude = { desktop: boolean | null; code: boolean | null };
/** What TimeBox does on a computer while its window is closed. */
export type Desk = { reminders: boolean; login: boolean };
export type Way = 'apple' | 'google';
/** Another device that signed in. The person compares the number. */
export type Wanting = { id: string; name: string; number: string };
/** `new`: nothing syncs under that account yet. `syncing`: this device now waits to be let in. `here`: it was in already. */
export type SignedIn = { email: string | null; account: 'new' | 'syncing' | 'here' };
/** `code` is shown while this device waits for another one to let it in. */
export type Sync = {
  on: boolean; code: string | null; syncedAt: number | null; problem: string; leftOut: boolean; address: string;
  /** This device signed in and waits to be let in. */
  arriving: { number: string | null; same: boolean } | null;
  wanting: Wanting[];
  accounts: Way[];
  members: { id: string; role: 'device' | 'ai'; name: string; since: number; here: boolean }[];
};
export type Trial = { daysLeft: number; ended: boolean };
export type Update = { version: string };
export type Repeat = 'daily' | 'weekdays' | 'weekly' | 'monthly' | 'yearly';
export type Step = { id: string; title: string; done: boolean };
export type List = { id: string; name: string };
export type Account = { id: string; service: string; address: string; checkedAt: number | null; problem: string };
export type Edit = Pick<Item, 'title' | 'priority' | 'due' | 'allDay' | 'repeat' | 'list'>;
export type Item = {
  id: string;
  title: string;
  ask: string;
  kind: 'mail' | 'ai' | 'own';
  service: string;
  reference: string;
  project: string;
  from: string;
  url: string;
  icon: string;
  state: 'open' | 'working' | 'done';
  priority: number;
  due: number | null;
  allDay: boolean;
  repeat: Repeat | null;
  list: string | null;
  steps: Step[];
  snoozeUntil: number | null;
  options: string[];
  draft: { service: string; to: string; body: string } | null;
  createdAt: number;
  activityAt: number;
  doneAt: number | null;
  /** AI services the person let in can see it from elsewhere. */
  shared: boolean;
};

export const api = {
  items: () => invoke<Item[]>('items'),
  history: (id: string) => invoke<Entry[]>('history', { id }),
  add: (title: string) => invoke<Item>('add', { title }),
  note: (id: string, text: string) => invoke<void>('note', { id, text }),
  finish: (id: string) => invoke<void>('finish', { id }),
  reopen: (id: string) => invoke<void>('reopen', { id }),
  edit: (id: string, edit: Edit) => invoke<void>('edit', { id, edit }),
  remove: (id: string) => invoke<void>('delete', { id }),
  addStep: (id: string, title: string) => invoke<void>('add_step', { id, title }),
  checkStep: (step: string, done: boolean) => invoke<void>('check_step', { step, done }),
  removeStep: (step: string) => invoke<void>('delete_step', { step }),
  share: (id: string, on: boolean) => invoke<void>('share', { id, on }),
  trial: () => invoke<Trial>('trial'),
  /** Says where the file is. */
  export: () => invoke<string>('export'),
  syncStatus: () => invoke<Sync>('sync_status'),
  syncStart: () => invoke<string>('sync_start'),
  syncAsk: () => invoke<void>('sync_ask'),
  syncStopAsking: () => invoke<void>('sync_stop_asking'),
  syncWays: () => invoke<Record<Way, boolean>>('sync_ways'),
  syncSignIn: (way: Way) => invoke<SignedIn>('sync_sign_in', { way }),
  syncCancelSignIn: () => invoke<void>('sync_cancel_sign_in'),
  syncBegin: (over: boolean) => invoke<string>('sync_begin', { over }),
  syncSame: () => invoke<void>('sync_same'),
  syncAllow: (id: string, number: string) => invoke<void>('sync_allow', { id, number }),
  syncRefuse: (id: string) => invoke<void>('sync_refuse', { id }),
  syncLook: (on: boolean) => invoke<void>('sync_look', { on }),
  syncRecover: (code: string) => invoke<void>('sync_recover', { code }),
  syncAdd: (code: string) => invoke<void>('sync_add', { code }),
  syncRemove: (id: string) => invoke<void>('sync_remove', { id }),
  syncLeave: () => invoke<void>('sync_leave'),
  syncEnd: () => invoke<void>('sync_end'),
  aiAsking: (code: string) => invoke<{ name: string; site: string }>('ai_asking', { code }),
  aiConnect: () => invoke<void>('ai_connect'),
  aiDisconnect: (id: string) => invoke<void>('ai_disconnect', { id }),
  lists: () => invoke<List[]>('lists'),
  addList: (name: string) => invoke<List>('add_list', { name }),
  removeList: (id: string) => invoke<void>('delete_list', { id }),
  googleAvailable: () => invoke<boolean>('google_available'),
  accounts: () => invoke<Account[]>('accounts'),
  connectGoogle: () => invoke<void>('connect_google'),
  cancelGoogle: () => invoke<void>('cancel_google'),
  disconnect: (id: string) => invoke<void>('disconnect', { id }),
  checkMail: () => invoke<void>('check_mail'),
  aiStatus: () => invoke<Ai>('ai_status'),
  aiTurnOn: () => invoke<void>('ai_turn_on'),
  aiStop: () => invoke<void>('ai_stop'),
  aiTurnOff: () => invoke<void>('ai_turn_off'),
  draftReply: (id: string, say: string) => invoke<void>('draft_reply', { id, say }),
  replyTo: (id: string) => invoke<Recipients>('reply_to', { id }),
  allowSending: (id: string) => invoke<void>('allow_sending', { id }),
  sendReply: (id: string, to: string[]) => invoke<Item>('send_reply', { id, to }),
  saveDraft: (id: string, body: string) => invoke<void>('save_draft', { id, body }),
  voiceStatus: () => invoke<Ai>('voice_status'),
  voiceTurnOn: () => invoke<void>('voice_turn_on'),
  voiceStop: () => invoke<void>('voice_stop'),
  voiceTurnOff: () => invoke<void>('voice_turn_off'),
  listen: () => invoke<void>('listen'),
  heard: (keep: boolean) => invoke<string>('heard', { keep }),
  claude: () => invoke<Claude>('claude'),
  setClaude: (place: 'desktop' | 'code', on: boolean) => invoke<void>('set_claude', { place, on }),
  problems: () => invoke<{ on: boolean; seen: boolean }>('problems'),
  setProblems: (on: boolean) => invoke<void>('set_problems', { on }),
  showLog: () => invoke<void>('show_log'),
  desk: () => invoke<Desk>('desk'),
  setReminders: (on: boolean) => invoke<void>('set_reminders', { on }),
  setLogin: (on: boolean) => invoke<void>('set_login', { on }),
  pendingUpdate: () => invoke<Update | null>('pending_update'),
  checkUpdate: () => invoke<Update | null>('check_update'),
  installUpdate: () => invoke<void>('install_update'),
  snooze: (id: string, until: number | null) => invoke<void>('snooze', { id, until }),
};
