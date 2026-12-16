// Pure parsing and prompt building. No I/O, so it is easy to test.

export const CLIS = ['claude', 'codex', 'gemini'];
export const EFFORTS = ['minimal', 'low', 'medium', 'high', 'xhigh', 'max'];

// /<cli>_<model>[_<effort>] — e.g. /claude_opus_medium, /codex_gpt-5_high, /gemini_pro
const ALIAS = new RegExp(
  `/(${CLIS.join('|')})_([A-Za-z0-9\\-]+(?:\\.\\d+)*)(?:_(${EFFORTS.join('|')}))?(?![A-Za-z0-9_\\-])`,
  'g',
);

export function aliasName(a) {
  return `/${a.cli}_${a.model}${a.effort ? `_${a.effort}` : ''}`;
}

export function findAliases(text) {
  const seen = new Set();
  const found = [];
  for (const m of text.matchAll(ALIAS)) {
    const alias = { cli: m[1], model: m[2], effort: m[3] ?? null };
    const key = aliasName(alias).toLowerCase();
    if (!seen.has(key)) {
      seen.add(key);
      found.push(alias);
    }
  }
  return found;
}

const BUILTINS = new Set(['ajuda', 'help', 'nova', 'new', 'status', 'modelos']);

/** @returns {{kind:'builtin',name:string}|{kind:'task',lead:object,peers:object[],task:string}|{kind:'none'}} */
export function parseMessage(text) {
  const trimmed = text.trim();
  const builtin = /^\/([a-z]+)\s*$/i.exec(trimmed);
  if (builtin && BUILTINS.has(builtin[1].toLowerCase())) {
    return { kind: 'builtin', name: builtin[1].toLowerCase() };
  }
  const aliases = findAliases(trimmed);
  if (!aliases.length) return { kind: 'none' };
  // The first alias in the message leads; any others are peers it may consult.
  const [lead, ...peers] = aliases;
  return { kind: 'task', lead, peers, task: trimmed };
}

/** A line of the form `ASK /claude_opus: question` asks the gateway to consult a peer. */
export function parseAsk(reply, peers) {
  const m = /^\s*ASK\s+(\/\S+?)\s*:\s*([\s\S]+)$/.exec(reply.trim());
  if (!m) return null;
  const [peer] = findAliases(m[1]);
  if (!peer) return null;
  const allowed = peers.some((p) => aliasName(p).toLowerCase() === aliasName(peer).toLowerCase());
  return allowed ? { peer, message: m[2].trim() } : null;
}

export function buildLeadPrompt({ task, peers, history, replies }) {
  const parts = [];
  parts.push(
    'You are an agent reached through a WhatsApp gateway. Answer concisely in the language of the request, in plain text without markdown tables.',
  );
  if (peers.length) {
    parts.push(
      `You may consult these peer agents: ${peers.map(aliasName).join(', ')}.\n` +
        'To consult one, reply with exactly one line `ASK /alias: your question` and nothing else. ' +
        'The gateway will return the peer\'s answer as `REPLY from /alias: ...`. ' +
        'When you have what you need, reply with the final answer for the user.',
    );
  }
  if (history.length) {
    parts.push(
      'Conversation so far:\n' + history.map((h) => `${h.role}: ${h.text}`).join('\n'),
    );
  }
  parts.push(`User request:\n${task}`);
  for (const r of replies) parts.push(`REPLY from ${r.alias}: ${r.text}`);
  return parts.join('\n\n');
}

export function buildPeerPrompt({ from, message }) {
  return (
    `The agent ${from} asks for your help through a gateway. Answer concisely and directly.\n\n${message}`
  );
}

export function chunk(text, size = 3500) {
  const out = [];
  let rest = text.trim();
  while (rest.length > size) {
    let cut = rest.lastIndexOf('\n', size);
    if (cut < size / 2) cut = rest.lastIndexOf(' ', size);
    if (cut < size / 2) cut = size;
    out.push(rest.slice(0, cut).trim());
    rest = rest.slice(cut).trim();
  }
  if (rest) out.push(rest);
  return out;
}

export function helpText() {
  return [
    '*Angelos WhatsApp*',
    '',
    'Comece a mensagem com um agente: /<cli>_<modelo>_<esforço>',
    '• /claude_opus_medium  /claude_sonnet_low',
    '• /codex_gpt-5_high',
    '• /gemini_pro  /gemini_flash',
    'CLIs: ' + CLIS.join(', ') + '. Esforço (opcional): ' + EFFORTS.join(', ') + '.',
    '',
    'Para um agente falar com outro, cite os dois:',
    '/claude_opus_medium conecte-se com /gemini_flash_low e revisem a tarefa X',
    'O primeiro lidera e pode consultar os outros.',
    '',
    '/nova  limpa a conversa deste chat',
    '/status  mostra o que está rodando',
    '/ajuda  esta lista',
  ].join('\n');
}
