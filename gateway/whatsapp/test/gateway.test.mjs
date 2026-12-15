import assert from 'node:assert/strict';
import { test } from 'node:test';
import { aliasName, chunk, findAliases, parseAsk, parseMessage } from '../commands.mjs';
import { orchestrate } from '../orchestrator.mjs';
import { buildArgs } from '../runners.mjs';

test('parses cli, model and effort from an alias', () => {
  assert.deepEqual(findAliases('/claude_opus_medium faça x'), [{ cli: 'claude', model: 'opus', effort: 'medium' }]);
  assert.deepEqual(findAliases('/codex_gpt-5.1_high'), [{ cli: 'codex', model: 'gpt-5.1', effort: 'high' }]);
  assert.deepEqual(findAliases("/gemini_pro, ok. /codex_gpt-5.1."), [{ cli: "gemini", model: "pro", effort: null }, { cli: "codex", model: "gpt-5.1", effort: null }]);
  assert.deepEqual(findAliases('/unknown_x /claude'), []);
});

test('first alias leads and later ones are peers, without duplicates', () => {
  const m = parseMessage('/claude_opus_medium conecte-se com /gemini_flash_low e /gemini_flash_low tarefa');
  assert.equal(m.kind, 'task');
  assert.equal(aliasName(m.lead), '/claude_opus_medium');
  assert.deepEqual(m.peers.map(aliasName), ['/gemini_flash_low']);
});

test('builtins and plain chatter', () => {
  assert.deepEqual(parseMessage('/ajuda'), { kind: 'builtin', name: 'ajuda' });
  assert.deepEqual(parseMessage('oi tudo bem'), { kind: 'none' });
});

test('ASK is accepted only for declared peers', () => {
  const peers = findAliases('/gemini_flash_low');
  assert.equal(parseAsk('ASK /gemini_flash_low: qual a capital?', peers).message, 'qual a capital?');
  assert.equal(parseAsk('ASK /gemini_pro: x', peers), null);
  assert.equal(parseAsk('resposta final', peers), null);
});

test('orchestrate lets the lead consult a peer then answer', async () => {
  const calls = [];
  const run = async (alias, prompt) => {
    calls.push(aliasName(alias));
    if (alias.cli === 'gemini') return 'Brasília';
    return prompt.includes('REPLY from /gemini_flash_low:') ? 'Final: Brasília' : 'ASK /gemini_flash_low: capital do Brasil?';
  };
  const { lead, peers, task } = parseMessage('/claude_opus conecte-se com /gemini_flash_low: capital?');
  const out = await orchestrate({ lead, peers, task, history: [], run });
  assert.equal(out, 'Final: Brasília');
  assert.deepEqual(calls, ['/claude_opus', '/gemini_flash_low', '/claude_opus']);
});

test('builds CLI arguments without user text', () => {
  const claude = buildArgs({ cli: 'claude', model: 'opus', effort: 'medium' }).args;
  assert.deepEqual(claude.slice(0, 3), ['-p', '--model', 'opus']);
  assert.ok(claude.includes('--effort'));
  const codex = buildArgs({ cli: 'codex', model: 'gpt-5', effort: 'low' }, { cwd: '/w', outputFile: '/o' }).args;
  assert.ok(codex.includes('model_reasoning_effort="low"') && codex.at(-1) === '-');
  assert.ok(buildArgs({ cli: 'gemini', model: 'flash', effort: null }).args.includes('flash'));
});

test('chunks long replies on boundaries', () => {
  const parts = chunk('palavra '.repeat(1000), 500);
  assert.ok(parts.length > 1 && parts.every((p) => p.length <= 500));
});
