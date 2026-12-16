// Runs a lead agent and lets it consult peers, using the injected `run` function.
import { aliasName, buildLeadPrompt, buildPeerPrompt, parseAsk } from './commands.mjs';

export async function orchestrate({ lead, peers, task, history, run, maxRounds = 3, onStep = () => {} }) {
  const replies = [];
  let reply = '';
  for (let round = 0; round <= maxRounds; round++) {
    onStep({ agent: aliasName(lead), round });
    reply = await run(lead, buildLeadPrompt({ task, peers, history, replies }));
    const ask = round < maxRounds ? parseAsk(reply, peers) : null;
    if (!ask) return reply;
    onStep({ agent: aliasName(ask.peer), round, peer: true });
    const text = await run(ask.peer, buildPeerPrompt({ from: aliasName(lead), message: ask.message })).catch(
      (e) => `(falhou: ${e.message})`,
    );
    replies.push({ alias: aliasName(ask.peer), text });
  }
  return reply;
}
