import { execFile } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { promisify } from 'node:util';

const chrome = process.env.GSX_CHROME ?? (process.platform === 'darwin'
  ? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  : 'google-chrome');

const [entry, wasm] = await Promise.all([
  readFile(new URL(import.meta.resolve('@meritt/gsx-wasm'))),
  readFile(new URL(import.meta.resolve('@meritt/gsx-wasm/gsx.wasm'))),
]);
const page = `<!doctype html>
<meta charset="utf-8">
<link rel="icon" href="data:,">
<output></output>
<script type="module">
  import { load } from './gsx.js';

  const result = document.querySelector('output');
  try {
    const gsx = await load();
    const text = 'Hello **browser**';
    if (gsx.serialize(text) !== text || !gsx.targets().some(({ name }) => name === 'x-plain')) {
      throw new Error('Unexpected serialization or target list');
    }
    result.dataset.result = 'pass';
  } catch (error) {
    result.textContent = String(error);
  }
</script>`;

const assets = new Map([
  ['/', ['text/html; charset=utf-8', page]],
  ['/gsx.js', ['text/javascript', entry]],
  ['/gsx.wasm', ['application/wasm', wasm]],
]);
const served = new Set();
const server = createServer((request, response) => {
  const asset = request.method === 'GET' && assets.get(request.url);
  if (!asset) {
    response.writeHead(404).end();
    return;
  }
  served.add(request.url);
  response.writeHead(200, { 'Content-Type': asset[0] }).end(asset[1]);
});
const profile = await mkdtemp(resolve('chrome-'));
try {
  await new Promise((ready, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', ready);
  });
  const execute = promisify(execFile);
  const { stdout } = await execute(chrome, [
    '--headless', '--disable-background-networking', '--disable-component-update', '--disable-sync',
    '--no-first-run', '--no-default-browser-check', '--no-proxy-server',
    '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
    `--user-data-dir=${profile}`, '--virtual-time-budget=15000', '--dump-dom',
    `http://127.0.0.1:${server.address().port}/`,
  ], { timeout: 45_000, killSignal: 'SIGKILL' });
  if (!stdout.includes('<output data-result="pass">') || served.size !== assets.size) {
    throw new Error(`The installed ESM and Wasm did not pass the browser smoke test:\n${stdout}`);
  }
  const { stdout: version } = await execute(chrome, ['--version'], { timeout: 5_000, killSignal: 'SIGKILL' });
  console.log(`${version.trim()}: installed ESM and Wasm passed default load() over 127.0.0.1`);
} finally {
  if (server.listening) {
    const closed = new Promise((ready) => server.close(ready));
    server.closeAllConnections();
    await closed;
  }
  await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
}
