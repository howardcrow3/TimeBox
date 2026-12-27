/* Every mail or AI service TimeBox can use. The rest of the page never names a service: it asks these.
   To add one: write its entry here, add its host tools to the artifact's declaration, and add agent/connectors/<id>.md.

   Mail: read(ref, x)  -> [{key, msgId, at, who: 'you'|'other', name, text}]   (leave out if it can't be read live)
         send(draft, body, x)                                                   (leave out if it can't send)
   AI:   wake(item, x) -> true if it started right away, false if it will see the task at its next check
         check(x)      -> the same, for a look at everything
   x: {call(server, tool, args), connections: {id: doc}, projects: [doc]} */
const cleanMail = s => {
  s = String(s || '').replace(/[\u034f\u200b-\u200f\u00ad\ufeff\u2007]/g, '').replace(/\]\(\s*https?:[^)]*\)/g, ']').replace(/<https?:[^>]*>/g, '').replace(/https?:\/\/\S{70,}/g, '[link]')
    .replace(/\[\s*\]/g, '').replace(/\[\s*([^\]]*?)\s*\]/g, '$1').replace(/^[\s|]+$/gm, '').replace(/^\s*\|\s*|\s*\|\s*$/gm, '').replace(/^#+\s*/gm, '').replace(/[ \t]+/g, ' ');
  const q = s.search(/\nOn .{6,120}wrote:|\n>|\nEmail Reference ID/);
  if (q > 0) s = s.slice(0, q);
  return s.replace(/\n\s*\n\s*(\n\s*)+/g, '\n\n').trim();
};

const MAIL = {
  gmail: {
    name: 'Gmail', icon: 'envelope', hue: 8, open: 'Open in Gmail',
    async read(ref, x) {
      const r = await x.call('Gmail', 'get_thread', { threadId: ref.thread }), p = typeof r.payload === 'string' ? JSON.parse(r.payload) : r.payload;
      return (p.messages || []).map(m => {
        const me = (m.labelIds || []).includes('SENT'), n = (m.addressDisplayNames || []).find(a => a.emailAddress === m.sender)?.displayName;
        return { key: m.id, msgId: m.id, at: +m.internalDate || Date.parse(m.date), who: me ? 'you' : 'other', name: me ? 'You' : n || m.sender, text: cleanMail(m.plaintextBody || m.snippet) };
      });
    },
    send: (d, body, x) => x.call('Gmail', 'reply', { messageId: d.replyTo, body, ...(/@/.test(d.to || '') && { to: [d.to] }) }),
  },
};

const claudeWake = async (x, id) => { if (!id) return false; try { await x.call('Claude Code Remote', 'fire_trigger', { trigger_id: id }); return true } catch (e) { console.warn('wake', e?.code, e?.message); return false } };
const AI = {
  claude: {
    name: 'Claude', icon: 'robot', hue: 24, open: 'Open in Claude',
    wake: (i, x) => claudeWake(x, x.projects.find(p => p.id === i.projectId)?.triggerId || x.connections.claude?.trigger),
    check: async x => (await Promise.all([...new Set([x.connections.claude?.trigger, ...x.projects.map(p => p.triggerId)])].filter(Boolean).map(t => claudeWake(x, t)))).some(Boolean),
  },
};

/* Shown on the Connections screen as not built yet. */
const PLANNED = {
  mail: [['Outlook', 'envelope', 212, 'Mail in a Microsoft account'], ['iCloud Mail', 'cloud', 196, 'Mail in an Apple account'], ['Another mail service', 'envelope', 262, 'Any provider with standard mail access']],
  ai: [['ChatGPT', 'chat-circle', 160, 'Hand tasks over and get results back'], ['Gemini', 'sparkle', 222, 'Hand tasks over and get results back'], ['Another AI service', 'robot', 290, 'Anything that can take a task and report back']],
};
