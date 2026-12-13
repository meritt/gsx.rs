import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { hash } from 'node:crypto';
import { readFileSync, statSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import { join, resolve } from 'node:path';
import { setImmediate } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const inputs = process.env.GSX_BENCH_INPUTS ?? resolve(import.meta.dirname, '../../../testdata/bench');
const {
  values: args,
  positionals: [out]
} = parseArgs({
  allowPositionals: true,
  options: {
    budget: { type: 'string', default: '500' },
    'child-memory': { type: 'string' },
    'child-lifetime': { type: 'string' },
    capacity: { type: 'boolean' },
    retain: { type: 'boolean', default: false },
    lifetime: { type: 'boolean' },
    'child-cold': { type: 'boolean' },
    'child-api': { type: 'string' },
    warm: { type: 'boolean' }
  }
});

function expand(source, blocks) {
  if (typeof source === 'string') {
    return source;
  }
  if (source.block !== undefined) {
    return blocks[source.block];
  }
  if (source.concat !== undefined) {
    return source.concat.map((part) => expand(part, blocks)).join('');
  }
  if (source.ramp !== undefined) {
    const { pre, step, from } = source.ramp;
    return Array.from({ length: source.times }, (_, i) => pre + step.repeat(from + i)).join('');
  }
  const unit = expand(source.repeat, blocks);
  if (source.times !== undefined) {
    return unit.repeat(source.times);
  }
  return unit.repeat(Math.max(1, Math.floor(source.until / unit.length)));
}

function loadCases() {
  const spec = JSON.parse(readFileSync(join(inputs, 'cases.json'), 'utf8'));
  const posts = readFileSync(join(inputs, 'typical.jsonl'), 'utf8')
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line));
  const typical = posts.map(({ markdown }) => markdown);
  const cases = spec.cases.map(({ id, group, source }) => ({ id, group, markdown: expand(source, spec.blocks) }));
  return { typical, cases, posts };
}

async function loadPackage() {
  const { load } = await import('@meritt/gsx-wasm');
  return load();
}

async function loadParse() {
  const api = await loadPackage();
  return (markdown) => api.parse(markdown);
}

function stats(samples, observation) {
  const sorted = samples.toSorted((a, b) => a - b);
  const last = sorted.length - 1;
  const index = (q) => Math.min(last, Math.floor(q * sorted.length));
  const p95 = index(0.95);
  const round = (value) => Math.round(value * 1e6) / 1e6;
  return {
    unit: 'ms',
    observation,
    samples: sorted.length,
    median: round(sorted[index(0.5)]),
    p95: round(sorted[p95]),
    p95Index: p95,
    p95IsMax: sorted[p95] === sorted[last],
    min: round(sorted[0])
  };
}

function sample(fn, budget) {
  const samples = [];
  const started = performance.now();
  while (samples.length < 3 || (performance.now() - started < budget && samples.length < 100)) {
    const start = performance.now();
    fn();
    samples.push(performance.now() - start);
  }
  return samples;
}

function measure(fn, budget, observation) {
  fn();
  globalThis.gc?.();
  return stats(sample(fn, budget), observation);
}

function outcome(parse, markdown) {
  try {
    parse(markdown);
    return 'accepted';
  } catch (error) {
    return typeof error?.code === 'string' ? error.code : (error?.name ?? 'Error');
  }
}

async function childMemory(id) {
  const { typical, cases } = loadCases();
  const parse = await loadParse();
  const markdowns = id === 'typical' ? typical : [cases.find((c) => c.id === id).markdown];
  globalThis.gc?.();
  const before = process.resourceUsage().maxRSS;
  const outcomes = markdowns.map((markdown) => outcome(parse, markdown));
  const after = process.resourceUsage().maxRSS;
  const rejected = outcomes.find((value) => value !== 'accepted');
  process.stdout.write(JSON.stringify({ outcome: rejected ?? 'accepted', maxRssKiB: after, deltaKiB: after - before }));
}

async function childCold() {
  const start = performance.now();
  const parse = await loadParse();
  const loaded = performance.now();
  parse('**Hello**, [world](https://example.com)!');
  const first = performance.now();
  process.stdout.write(JSON.stringify({ importMs: loaded - start, firstParseMs: first - loaded }));
}

function child(flags, input) {
  const result = spawnSync(process.execPath, ['--expose-gc', import.meta.filename, ...flags], {
    input,
    encoding: 'utf8',
    maxBuffer: 1 << 20
  });
  if (result.status !== 0) {
    throw new Error(`child ${flags.join(' ')} failed: ${result.stderr}`);
  }
  return JSON.parse(result.stdout);
}

async function snapshot() {
  await setImmediate();
  globalThis.gc();
  const { rss, heapUsed, heapTotal } = process.memoryUsage();
  return {
    rssBytes: rss || null, maxRssKiB: process.resourceUsage().maxRSS || null,
    heapUsedBytes: heapUsed, heapTotalBytes: heapTotal
  };
}

function parseOnce(api, markdown, retained) {
  const start = performance.now();
  const document = api.parse(markdown);
  const parseMs = performance.now() - start;
  if (retained) retained.push(document);
  return { parseMs, children: document.children.length, markers: document.markers.length };
}

async function childLifetime(mode, observe = snapshot) {
  assert.ok(mode === 'fresh' || mode === 'reused');
  const [short, large] = JSON.parse(readFileSync(0, 'utf8'));
  const before = await observe();
  const start = performance.now();
  const { load } = await import('@meritt/gsx-wasm');
  const imported = performance.now();
  const bytes = readFileSync(new URL('./gsx.wasm', import.meta.resolve('@meritt/gsx-wasm')));
  const read = performance.now();
  const module = await WebAssembly.compile(bytes);
  const compiled = performance.now();
  const ready = await observe();
  const retained = args.retain ? [] : null;
  const steps = [];
  let api;
  let instanceCall = 0;
  for (let cycle = 1; cycle <= 8; cycle++) {
    for (const [phase, markdown] of [['short', short], ['large', large], ['shortAgain', short]]) {
      let loadMs = null;
      if (mode === 'fresh' || !api) {
        api = undefined;
        const loading = performance.now();
        api = await load(module);
        loadMs = performance.now() - loading;
        instanceCall = 0;
      }
      const result = parseOnce(api, markdown, retained);
      const memory = await observe();
      steps.push({ cycle, phase, instanceCall: ++instanceCall, loadMs, ...result, memory });
    }
  }
  const held = retained?.length ?? 0;
  if (retained) retained.length = 0;
  const cleared = await observe();
  const version = api.VERSION;
  api = undefined;
  const dropped = await observe();
  return {
    mode, retain: args.retain, held, version,
    importMs: imported - start, readMs: read - imported, compileMs: compiled - read,
    before, ready, steps, cleared, dropped
  };
}

async function childCapacity(mode) {
  if (!process.features.inspector || process.permission?.has('inspector') === false) return null;
  const { Session } = await import('node:inspector/promises');
  const session = new Session();
  try {
    session.connect();
    const { result } = await session.post('Runtime.evaluate', { expression: 'WebAssembly.Memory.prototype' });
    const prototypeObjectId = result.objectId;
    async function capacities() {
      await setImmediate();
      globalThis.gc();
      const objectGroup = 'memories';
      const { objects } = await session.post('Runtime.queryObjects', { prototypeObjectId, objectGroup });
      const { result } = await session.post('Runtime.callFunctionOn', {
        objectId: objects.objectId,
        functionDeclaration: 'function () { return this.map(memory => memory.buffer.byteLength) }',
        returnByValue: true
      });
      await session.post('Runtime.releaseObjectGroup', { objectGroup });
      return result.value;
    }
    const { before, ready, steps, cleared, dropped } = await childLifetime(mode, capacities);
    if ([before, ready, dropped].some((sizes) => sizes?.length !== 0)) return null;
    if (cleared?.length !== 1 || steps.some(({ memory }) => memory?.length !== 1)) return null;
    return steps.map(({ memory }) => memory[0]);
  } catch (error) {
    if (error.code?.startsWith('ERR_INSPECTOR_')) return null;
    throw error;
  } finally {
    session.disconnect();
  }
}

function lifetime({ posts, cases }) {
  const short = posts.find((post) => post.id === 'basic.unicode');
  const large = cases.find((c) => c.id === 'long-128k');
  const input = JSON.stringify([short.markdown, large.markdown]);
  const runs = [];
  for (const flags of [[], ['--retain']]) {
    for (const mode of ['fresh', 'reused']) {
      const options = ['--child-lifetime', mode, ...flags];
      const run = child(options, input);
      run.linearMemoryBytes = child([...options, '--capacity'], input);
      runs.push(run);
    }
  }
  return {
    inputs: [short, large].map(({ id, markdown }) => ({ id, units: markdown.length, sha256: hash('sha256', markdown) })),
    warmUpCycles: 2,
    method: 'Each row starts in a new process, imports once and compiles the installed asset once. Fresh calls load(module) before every parse. Reused keeps one API across all cycles. Only calls on the reused instance after warm-up count as warmed. Release discards each result before sampling. Retain keeps all results until the last cycle ends.',
    memory: 'After an event loop turn and forced GC, RSS and maxRSS cover the process. Heap used and total cover V8. Cleared drops caller results with the last API still held. Dropped also releases that API. The ESM stays cached. Capacity and peak RSS do not establish object lifetime.',
    capacity: 'A separate process repeats each run with the in-process V8 inspector. Linear memory is buffer capacity in step order. It is unavailable unless exactly one WebAssembly.Memory is visible with the API held and none before loading or after release. Live Wasm allocation sizes are unavailable.',
    runs
  };
}

const bluesky = 'bluesky-entities';
const scenarios = [
  { id: 'normal', source: 'basic.unicode', target: bluesky, facts: {} },
  { id: 'exact', source: 'rich.boundary.text-300', target: bluesky, facts: {} },
  { id: 'one-over', source: 'rich.boundary.text-301', target: bluesky, facts: {} },
  { id: 'far-over', source: 'rich.boundary.text-12000', target: bluesky, facts: {} },
  { id: 'caption', source: 'rich.boundary.text-1025', target: 'telegram-html', facts: { media: 'image', mediaCount: 1 } },
  { id: 'thread', source: 'rich.boundary.text-2000', target: bluesky, facts: { overflow: 'thread' } }
];

const warmUpCalls = 5;

function warmed(fn, observation) {
  const warmUpMs = Array.from({ length: warmUpCalls }, () => {
    const start = performance.now();
    fn();
    return performance.now() - start;
  });
  globalThis.gc();
  let last;
  const samplesMs = sample(() => {
    last = fn();
  }, Number(args.budget));
  return { last, timing: { ...stats(samplesMs, observation), warmUpMs, samplesMs } };
}

async function childApi(method) {
  const input = JSON.parse(readFileSync(0, 'utf8'));
  const start = performance.now();
  const api = await loadPackage();
  const importMs = performance.now() - start;
  const call = () => api[method](...input);
  const before = process.resourceUsage().maxRSS;
  const first = performance.now();
  const value = call();
  const firstMs = performance.now() - first;
  const maxRssKiB = process.resourceUsage().maxRSS;
  const result = { importMs, firstMs, maxRssKiB, deltaKiB: maxRssKiB - before, value };
  if (args.warm) {
    const measured = warmed(call, `One warmed ${method} call`);
    assert.deepEqual(measured.last, value, method);
    result.warmed = measured.timing;
    if (method.endsWith('JSON')) {
      const decoded = warmed(() => JSON.parse(value), 'One JSON.parse of the returned string');
      assert.deepEqual(decoded.last, JSON.parse(value), `${method} decode`);
      result.decode = decoded.timing;
    }
  }
  process.stdout.write(JSON.stringify(result));
}

function series(method, input) {
  const flags = ['--child-api', method];
  const { value, warmed, decode, ...first } = child([...flags, '--warm', '--budget', args.budget], input);
  const cold = [first];
  while (cold.length < 5) {
    const { value: next, ...timing } = child(flags, input);
    assert.deepEqual(next, value, method);
    cold.push(timing);
  }
  return {
    value, decode,
    timing: {
      method, cold,
      importMs: stats(cold.map((c) => c.importMs), 'One package import and load in a fresh Node process'),
      firstMs: stats(cold.map((c) => c.firstMs), `First ${method} call after load`),
      warmed
    }
  };
}

function compare(method, key, parameters) {
  const input = JSON.stringify(parameters);
  const raw = series(`${method}JSON`, input);
  const typed = series(method, input);
  assert.deepEqual(JSON.parse(raw.value), { [key]: typed.value });
  return {
    value: typed.value,
    report: {
      wireBytes: Buffer.byteLength(raw.value),
      wireSha256: hash('sha256', raw.value),
      raw: raw.timing, typed: typed.timing, decode: raw.decode
    }
  };
}

function benchmark(scenario, posts) {
  const { id, source, target, facts } = scenario;
  const { markdown } = posts.find((post) => post.id === source);
  const serialized = compare('serialize', 'serialized', [markdown]);
  const projected = compare('project', 'projection', [markdown, target, facts]);
  const { value } = projected;
  assert.deepEqual(value.diagnostics, []);
  const parts = value.parts ?? [value];
  const measurements = parts.map((part) => part.measurements);
  const unit = id === 'caption' ? 'code-points' : 'graphemes';
  const limit = id === 'caption' ? 1024 : 300;
  for (const group of measurements) {
    const text = group.find((m) => m.field === 'text' && m.unit === unit);
    assert.equal(text.maximum, limit);
    assert.ok(text.value > 0 && text.value <= limit);
  }
  assert.equal(parts.length > 1, id === 'thread');
  if (id === 'thread') {
    assert.deepEqual(value.changes.map((c) => c.reason), ['text_threaded']);
  } else if (id === 'normal' || id === 'exact') {
    assert.deepEqual(value.changes, []);
    const emitted = value.measurements.find((m) => m.unit === unit).value;
    assert.ok(id === 'normal' ? emitted < limit : emitted === limit);
  } else {
    assert.deepEqual(value.changes.map((c) => c.reason), ['text_truncated']);
    const [{ truncated }] = value.changes;
    assert.deepEqual(truncated, { unit, maximum: limit, value: id === 'far-over' ? 12000 : limit + 1, exact: true });
  }
  const textBytes = parts.flatMap((part) => part.fields).reduce((sum, field) => sum + Buffer.byteLength(field.text), 0);
  return {
    ...scenario, units: markdown.length, inputBytes: Buffer.byteLength(markdown),
    serialize: { ...serialized.report, textBytes: Buffer.byteLength(serialized.value) },
    project: { ...projected.report, textBytes, measurements, changes: value.changes }
  };
}

async function main() {
  const budget = Number(args.budget);
  const reference = JSON.parse(process.env.GSX_BENCH_REFERENCE ?? '{"commit":null,"dirty":null}');
  const glue = new URL(import.meta.resolve('@meritt/gsx-wasm'));
  const wasm = fileURLToPath(new URL('./gsx.wasm', glue));
  const artifactsSha256 = {
    'package.json': hash('sha256', readFileSync(new URL('./package.json', glue))),
    'gsx.js': hash('sha256', readFileSync(glue)),
    'gsx.wasm': hash('sha256', readFileSync(wasm)),
    'bench.mjs': hash('sha256', readFileSync(import.meta.filename))
  };
  const { typical, cases, posts } = loadCases();
  const parse = await loadParse();
  const cold = Array.from({ length: 5 }, () => child(['--child-cold']));
  const results = [
    {
      id: 'typical',
      group: 'typical',
      documents: typical.length,
      units: typical.reduce((sum, markdown) => sum + markdown.length, 0),
      outcome: 'accepted',
      parse: measure(() => typical.forEach(parse), budget, 'One JS pass over all documents'),
      memory: child(['--child-memory', 'typical'])
    }
  ];
  for (const c of cases) {
    process.stderr.write(`${c.id}\n`);
    results.push({
      id: c.id,
      group: c.group,
      documents: 1,
      units: c.markdown.length,
      outcome: outcome(parse, c.markdown),
      parse: measure(() => outcome(parse, c.markdown), budget, 'One JS parse call'),
      memory: child(['--child-memory', c.id])
    });
  }
  const report = {
    reference: {
      ...reference,
      implementation: 'gsx-wasm',
      artifactsSha256
    },
    environment: {
      rustc: reference.rustc,
      node: process.version,
      v8: process.versions.v8,
      platform: `${os.platform()} ${os.release()} ${os.arch()}`,
      cpu: os.cpus()[0]?.model?.trim() || 'unavailable',
      availableParallelism: os.availableParallelism(),
      exposedGc: { parent: typeof globalThis.gc === 'function', children: true },
      date: new Date().toISOString()
    },
    preparation: {
      typical: { warmUpPasses: 1 },
      individual: { outcomeCalls: 1, warmUpCalls: 1 },
      installed: `Each method starts in fresh Node processes. The first process continues after its first call. Each warmed series excludes ${warmUpCalls} warm-up calls and a forced GC, then samples 3 to 100 calls with a ${budget} ms budget.`
    },
    memory: 'Node maxRSS is the child process RSS high-water mark in KiB. Delta is its increase across one parse pass or the first API call after loading. It does not measure retained memory.',
    budgetMs: budget,
    wasm: {
      bytes: statSync(wasm).size,
      gzip9Bytes: execFileSync('gzip', ['-9', '-c', wasm], { maxBuffer: 1 << 24 }).length
    },
    cold: {
      importMs: stats(cold.map(({ importMs }) => importMs), 'One import and load in a fresh Node process'),
      firstParseMs: stats(cold.map(({ firstParseMs }) => firstParseMs), 'First JS parse in a fresh Node process')
    },
    results,
    installed: scenarios.map((scenario) => benchmark(scenario, posts)),
    lifetime: lifetime({ posts, cases })
  };
  writeFileSync(out, `${JSON.stringify(report, null, 2)}\n`);
}

if (args['child-lifetime']) {
  const run = args.capacity ? childCapacity : childLifetime;
  process.stdout.write(JSON.stringify(await run(args['child-lifetime'])));
} else if (args.lifetime) {
  process.stdout.write(`${JSON.stringify(lifetime(loadCases()), null, 2)}\n`);
} else if (args['child-api']) {
  await childApi(args['child-api']);
} else if (args['child-memory'] !== undefined) {
  await childMemory(args['child-memory']);
} else if (args['child-cold']) {
  await childCold();
} else {
  if (!out) throw new Error('usage: node bench.mjs <report.json>');
  await main();
}
