// Runs one agent CLI headlessly and returns its final text.
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

/** Builds `{ args, outputFile? }` for an alias. Exported for tests. */
export function buildArgs(alias, { cwd, outputFile } = {}) {
  const { cli, model, effort } = alias;
  switch (cli) {
    case 'claude': {
      const args = ['-p', '--model', model, '--permission-mode', 'acceptEdits'];
      if (effort) args.push('--effort', effort);
      return { args };
    }
    case 'codex': {
      const args = ['exec', '-m', model, '--skip-git-repo-check', '--sandbox', 'workspace-write', '-C', cwd];
      if (effort) args.push('-c', `model_reasoning_effort="${effort}"`);
      if (outputFile) args.push('--output-last-message', outputFile);
      args.push('-');
      return { args, outputFile };
    }
    case 'gemini': {
      // Gemini CLI exposes no effort setting; the suffix is accepted and ignored.
            return {
        args: ['-m', model, '--approval-mode', 'auto_edit', '-p', 'Follow the request given on stdin.'],
      };
    }
    default:
      throw new Error(`Unknown CLI: ${cli}`);
  }
}

export async function runAgent(alias, prompt, { cwd, timeoutMs, env = {}, signal } = {}) {
  const scratch = alias.cli === 'codex' ? await mkdtemp(path.join(tmpdir(), 'angelos-wa-')) : null;
  const outputFile = scratch ? path.join(scratch, 'last.txt') : undefined;
  const { args } = buildArgs(alias, { cwd, outputFile });
  try {
    const stdout = await spawnCollect(alias.cli, args, prompt, { cwd, timeoutMs, env, signal });
    if (outputFile) {
      const last = await readFile(outputFile, 'utf8').catch(() => '');
      if (last.trim()) return last.trim();
    }
    return stdout.trim() || '(sem resposta)';
  } finally {
    if (scratch) await rm(scratch, { recursive: true, force: true });
  }
}

function spawnCollect(command, args, input, { cwd, timeoutMs, env, signal }) {
  return new Promise((resolve, reject) => {
    // Windows installs npm CLIs as .cmd shims, which need a shell, so arguments are quoted
    // by hand. They never contain user text: the prompt travels over stdin.
    const quote = (a) => (/[\s"]/.test(a) ? `"${a.replace(/"/g, '\\"')}"` : a);
    const win = process.platform === 'win32';
    const child = spawn(command, win ? args.map(quote) : args, {
      cwd,
      env: { ...process.env, ...env },
      shell: win,
      windowsHide: true,
      signal,
    });
    let out = '';
    let err = '';
    const timer = setTimeout(() => child.kill(), timeoutMs);
    child.stdout.on('data', (d) => (out += d));
    child.stderr.on('data', (d) => (err += d));
    child.on('error', (e) => {
      clearTimeout(timer);
      reject(e.code === 'ENOENT' ? new Error(`${command} não está instalado no PATH.`) : e);
    });
    child.on('close', (code, sig) => {
      clearTimeout(timer);
      if (sig) return reject(new Error(`${command} foi interrompido (${sig}) após ${Math.round(timeoutMs / 1000)}s.`));
      if (code !== 0) return reject(new Error(`${command} saiu com código ${code}: ${(err || out).trim().slice(-600)}`));
      resolve(out);
    });
    child.stdin.on('error', () => {});
    child.stdin.end(input);
  });
}
