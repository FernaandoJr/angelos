#!/usr/bin/env node
// Angelos WhatsApp gateway: chat with coding-agent CLIs from WhatsApp.
//   node gateway.mjs                 start (pairs first if not linked)
//   node gateway.mjs pair 5511999999999   link this number with a pairing code (no QR)
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { aliasName, chunk, helpText, parseMessage } from './commands.mjs';
import { orchestrate } from './orchestrator.mjs';
import { runAgent } from './runners.mjs';

const DATA =
  process.env.ANGELOS_WHATSAPP_DIR ??
  (process.platform === 'win32'
    ? path.join(process.env.LOCALAPPDATA ?? os.homedir(), 'Angelos', 'whatsapp')
    : path.join(process.env.XDG_DATA_HOME ?? path.join(os.homedir(), '.local', 'share'), 'angelos', 'whatsapp'));
const CONFIG = path.join(DATA, 'config.json');
const DEFAULTS = {
  // Phone numbers (digits only, with country code) allowed to talk to agents.
  // Messages from anyone else are ignored without a reply. Your own number's
  // "message yourself" chat is always allowed.
  allowed: [],
  // Working directory the agents run in.
  cwd: path.join(DATA, 'workspace'),
  timeoutSeconds: 900,
  maxPeerRounds: 3,
  // Extra environment per CLI, e.g. { "claude": { "CLAUDE_CONFIG_DIR": "C:/path/to/profile" } }.
  env: {},
};

const digits = (jid) => (jid ?? '').split('@')[0].split(':')[0].replace(/\D/g, '');

async function loadConfig() {
  await mkdir(DATA, { recursive: true });
  let saved = {};
  try {
    saved = JSON.parse(await readFile(CONFIG, 'utf8'));
  } catch (e) {
    if (e.code !== 'ENOENT') throw new Error(`config.json inválido: ${e.message}`);
    await writeFile(CONFIG, JSON.stringify(DEFAULTS, null, 2));
  }
  const config = { ...DEFAULTS, ...saved };
  config.allowed = config.allowed.map((n) => String(n).replace(/\D/g, ''));
  await mkdir(config.cwd, { recursive: true });
  return config;
}

async function waVersion(fetchLatestBaileysVersion) {
  // WhatsApp expires old Web versions; Baileys' pinned one can lag and yield 405 on connect.
  try {
    const r = await fetch('https://raw.githubusercontent.com/wppconnect-team/wa-version/main/versions.json', {
      signal: AbortSignal.timeout(10_000),
    });
    const m = /(\d+)\.(\d+)\.(\d+)/.exec(String((await r.json()).currentVersion ?? ''));
    if (m) return { version: [Number(m[1]), Number(m[2]), Number(m[3])] };
  } catch {}
  return fetchLatestBaileysVersion();
}

async function main() {
  const [command, phoneArg] = process.argv.slice(2);
  const config = await loadConfig();
  const baileys = await import('@whiskeysockets/baileys');
  const { makeWASocket, useMultiFileAuthState, DisconnectReason, fetchLatestBaileysVersion } = baileys;
  const { state, saveCreds } = await useMultiFileAuthState(path.join(DATA, 'session'));
  const pairPhone = command === 'pair' ? String(phoneArg ?? '').replace(/\D/g, '') : '';
  if (command === 'pair' && pairPhone.length < 10) {
    throw new Error('Uso: node gateway.mjs pair <número com DDI, só dígitos>');
  }

  const chats = new Map(); // chat jid -> { history, queue, running }
  const log = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);

  async function connect() {
    const { version } = await waVersion(fetchLatestBaileysVersion);
    const sock = makeWASocket({
      version,
      auth: state,
      printQRInTerminal: false,
      browser: ['Angelos', 'Desktop', '1.0'],
      syncFullHistory: false,
      markOnlineOnConnect: false,
    });
    sock.ev.on('creds.update', saveCreds);

    if (!state.creds.registered) {
      if (!pairPhone) {
        console.error('Sessão não vinculada. Rode: node gateway.mjs pair <seu número com DDI>');
        process.exit(2);
      }
      await new Promise((r) => setTimeout(r, 3000));
      const code = await sock.requestPairingCode(pairPhone);
      console.log(`\nCódigo de pareamento: ${code}\nNo WhatsApp: Aparelhos conectados → Conectar com número de telefone.\n`);
    }

    sock.ev.on('connection.update', ({ connection, lastDisconnect }) => {
      if (connection === 'open') {
        log(`conectado como ${digits(sock.user?.id)}`);
        if (command === 'pair') log('Vinculado. Pode fechar e iniciar sem "pair".');
      }
      if (connection === 'close') {
        const status = lastDisconnect?.error?.output?.statusCode;
        if (status === DisconnectReason.loggedOut) {
          log('Sessão encerrada pelo WhatsApp. Apague a pasta session e pareie de novo.');
          process.exit(3);
        }
        log(`conexão fechada (${status ?? '?'}), reconectando…`);
        setTimeout(() => connect().catch((e) => log('erro:', e.message)), 3000);
      }
    });

    sock.ev.on('messages.upsert', ({ messages, type }) => {
      if (type !== 'notify') return;
      for (const msg of messages) handle(sock, msg).catch((e) => log('erro:', e.message));
    });
  }

  function allowed(sock, msg) {
    const own = digits(sock.user?.id);
    const chat = msg.key.remoteJid;
    if (msg.key.fromMe) return digits(chat) === own; // only the "message yourself" chat
    if (chat.endsWith('@g.us')) return false; // groups are not supported
    const sender = digits(msg.key.remoteJidAlt ?? chat);
    return config.allowed.includes(sender);
  }

  async function handle(sock, msg) {
    const text = msg.message?.conversation ?? msg.message?.extendedTextMessage?.text ?? '';
    if (!text || !msg.key.remoteJid || msg.key.remoteJid === 'status@broadcast') return;
    if (!allowed(sock, msg)) {
      if (text.startsWith('/')) log(`ignorado: ${digits(msg.key.remoteJidAlt ?? msg.key.remoteJid)} não está em "allowed"`);
      return;
    }
    const parsed = parseMessage(text);
    if (parsed.kind === 'none') return;
    const chat = msg.key.remoteJid;
    const reply = (t) => send(sock, chat, t);
    const entry = chats.get(chat) ?? { history: [], tail: Promise.resolve(), running: null };
    chats.set(chat, entry);

    if (parsed.kind === 'builtin') {
      if (parsed.name === 'nova' || parsed.name === 'new') {
        entry.history = [];
        return reply('Conversa limpa.');
      }
      if (parsed.name === 'status') {
        return reply(entry.running ? `Rodando: ${entry.running}` : 'Nada rodando.');
      }
      return reply(helpText());
    }

    // One task at a time per chat; later ones wait their turn.
    entry.tail = entry.tail.then(async () => {
      await sock.sendPresenceUpdate('composing', chat).catch(() => {});
      const run = (alias, prompt) =>
        runAgent(alias, prompt, {
          cwd: config.cwd,
          timeoutMs: config.timeoutSeconds * 1000,
          env: config.env[alias.cli] ?? {},
        });
      try {
        const answer = await orchestrate({
          lead: parsed.lead,
          peers: parsed.peers,
          task: parsed.task,
          history: entry.history,
          run,
          maxRounds: config.maxPeerRounds,
          onStep: ({ agent }) => (entry.running = agent),
        });
        entry.history.push({ role: 'user', text: parsed.task }, { role: aliasName(parsed.lead), text: answer });
        entry.history = entry.history.slice(-8);
        await reply(answer);
      } catch (e) {
        await reply(`Falhou: ${e.message}`);
      } finally {
        entry.running = null;
        await sock.sendPresenceUpdate('paused', chat).catch(() => {});
      }
    });
  }

  async function send(sock, jid, text) {
    for (const part of chunk(text)) await sock.sendMessage(jid, { text: part });
  }

  await connect();
}

main().catch((e) => {
  console.error(e.message);
  process.exit(1);
});
