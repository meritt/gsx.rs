import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';

const repo = resolve(import.meta.dirname, '../../..');
const {
  values: args,
  positionals: [glue, out]
} = parseArgs({
  allowPositionals: true,
  options: {
    budget: { type: 'string', default: '500' },
    'binding-inputs': { type: 'boolean' },
    'binding-profile': { type: 'boolean' },
    'binding-artifact': { type: 'string' },
    'binding-rows': { type: 'string' },
    'binding-extra': { type: 'boolean' },
    'binding-child': { type: 'string' },
    'child-memory': { type: 'string' }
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
  const spec = JSON.parse(readFileSync(join(repo, 'testdata/bench/cases.json'), 'utf8'));
  const typical = readFileSync(join(repo, 'testdata/bench/typical.jsonl'), 'utf8')
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line).markdown);
  const cases = spec.cases.map(({ id, group, source }) => ({ id, group, markdown: expand(source, spec.blocks) }));
  return { typical, cases };
}

function bindingInputs() {
  const { typical, cases } = loadCases();
  const markdown = (id) => cases.find((item) => item.id === id).markdown;
  const reference = markdown('definition-references');
  const small = 'See https://example.com/a now.';
  const project = (id, markdown, facts = {}) =>
    ({ id, operation: 'project', markdown, target: 'x-plain', facts, media: [] });
  const document = (id, operation, markdown) => ({ id, operation, markdown, media: [] });
  const url = `${'word '.repeat(8)}<https://example.com/${'a'.repeat(4000)}> ${'word '.repeat(128).trimEnd()}`;
  return {
    rows: [
      document('typical-parse', 'parse', typical[9]),
      document('typical-serialize', 'serialize', typical[9]),
      project('typical-project', typical[9]),
      document('references-parse', 'parse', reference),
      document('references-serialize', 'serialize', reference),
      project('publication', markdown('long-4k'), { maxCharacters: 500, overflow: 'thread' }),
      project('url-fit', url, { maxCharacters: 80 }),
      project('thread-80-parts', 'word '.repeat(320).trimEnd(), { maxCharacters: 20, overflow: 'thread' })
    ],
    retention: [project('large', `${small}\n\n${markdown('long-128k')}`), project('small', small)],
    selection: {
      markdown: '::media{id="m0000"}', target: 'x-plain', media: [{ id: 'm0000' }],
      alt: 'A caption é 🙂'
    }
  };
}

const nanoseconds = () => process.hrtime.bigint();
const elapsed = (start) => Number(nanoseconds() - start);
const hash = (value) => createHash('sha256').update(value).digest('hex');
const gzip9Bytes = (file) => execFileSync('gzip', ['-9', '-c', file], { maxBuffer: 1 << 24 }).length;
const environment = () => ({
  node: process.version,
  platform: `${os.platform()} ${os.release()} ${os.arch()}`,
  cpu: os.cpus()[0]?.model
});
const packageModule = () => import(pathToFileURL(resolve(glue)).href);

function bindingCall(gsx, row, typed) {
  const method = gsx[typed ? row.operation : `${row.operation}JSON`];
  return row.operation === 'project'
    ? () => method(row.markdown, row.target, row.facts, row.media)
    : () => method(row.markdown, row.media);
}

function sampleCalls(call, heavy = false) {
  return Array.from({ length: heavy ? 1 : 4 }, () => {
    const start = nanoseconds();
    let warmupCalls = 0;
    while (elapsed(start) < (heavy ? 500 : 200) * 1e6) {
      call();
      warmupCalls++;
    }
    const warmupNs = elapsed(start);
    const samplesNs = Array.from({ length: heavy ? 50 : 128 }, () => {
      const start = nanoseconds();
      call();
      return elapsed(start);
    });
    return { warmupCalls, warmupNs, samplesNs };
  });
}

function selectionCall(gsx, selection, length, iterable, observe = () => {}) {
  const items = Array.from({ length }, (_, index) => ({
    id: `m${String(index).padStart(4, '0')}`, format: 'image', alt: selection.alt
  }));
  function* values() {
    for (const item of items) {
      observe();
      yield item;
    }
  }
  return () => {
    try {
      const json = gsx.projectJSON(selection.markdown, selection.target,
        { items: iterable ? values() : items }, selection.media);
      if (length > 1024) throw new Error('expected refusal');
      return json;
    } catch (error) {
      if (error.message !== `items has ${length} entries, over 1024`) throw error;
      return error.message;
    }
  };
}

async function bindingCold() {
  let start = nanoseconds();
  const { load } = await packageModule();
  const importNs = elapsed(start);
  start = nanoseconds();
  const gsx = await load();
  const loadNs = elapsed(start);
  start = nanoseconds();
  gsx.parse('**Hello**, [world](https://example.com)!');
  return { importNs, loadNs, firstParseNs: elapsed(start) };
}

async function bindingMemory(mode) {
  let memory;
  const Instance = WebAssembly.Instance;
  WebAssembly.Instance = new Proxy(Instance, {
    construct(target, params) {
      const instance = Reflect.construct(target, params);
      memory = instance.exports.memory;
      return instance;
    }
  });
  const encodeInto = TextEncoder.prototype.encodeInto;
  const decode = TextDecoder.prototype.decode;
  const setBytes = Uint8Array.prototype.set;
  const setWord = DataView.prototype.setUint32;
  let inputBytes = 0;
  let outputBytes = 0;
  let maxInputViewBytes = 0;
  let glueArrayBytes = 0;
  let measureCopies = false;
  TextEncoder.prototype.encodeInto = function (value, buffer) {
    const result = encodeInto.call(this, value, buffer);
    if (measureCopies && buffer.buffer === memory.buffer) {
      inputBytes += result.written;
      maxInputViewBytes = Math.max(maxInputViewBytes, buffer.byteLength);
    }
    return result;
  };
  TextDecoder.prototype.decode = function (buffer, ...options) {
    if (measureCopies && buffer?.buffer === memory.buffer) outputBytes += buffer.byteLength;
    return decode.call(this, buffer, ...options);
  };
  Uint8Array.prototype.set = function (source, offset) {
    if (measureCopies && this.buffer === memory.buffer) glueArrayBytes += source.length;
    return setBytes.call(this, source, offset);
  };
  DataView.prototype.setUint32 = function (offset, value, littleEndian) {
    if (measureCopies && this.buffer === memory.buffer) glueArrayBytes += 4;
    return setWord.call(this, offset, value, littleEndian);
  };
  const { load } = await packageModule();
  const gsx = await load();
  const inputs = bindingInputs();
  const checkpoint = () => {
    const { rss, heapUsed, external } = process.memoryUsage();
    return { rssBytes: rss, maxRssBytes: process.resourceUsage().maxRSS * 1024,
      v8HeapBytes: heapUsed, externalBytes: external, linearBytes: memory.buffer.byteLength,
      encodeIntoBytes: inputBytes, decoderBytes: outputBytes, maxInputViewBytes, glueArrayBytes };
  };
  const typed = mode.endsWith('-typed');
  const rowId = mode.slice(0, mode.lastIndexOf('-'));
  const row = inputs.rows.find(({ id }) => id === (rowId === 'references' ? 'references-parse' : rowId));
  const calls = row
    ? [bindingCall(gsx, row, typed)]
    : rowId === 'retention'
      ? inputs.retention.map((row) => bindingCall(gsx, row, typed))
      : [selectionCall(gsx, inputs.selection, Number(mode.split('-')[1]), mode.endsWith('iterable'))];
  globalThis.gc();
  const before = checkpoint();
  measureCopies = true;
  let result = calls[0]();
  const afterLarge = checkpoint();
  const outputKind = typeof result;
  result = undefined;
  const afterLargeDrop = checkpoint();
  if (calls.length === 2) for (let call = 0; call < 64; call++) calls[1]();
  const afterSmall = calls.length === 2 ? checkpoint() : null;
  globalThis.gc();
  return { before, afterLarge, afterLargeDrop, afterSmall, afterGC: checkpoint(), outputKind };
}

function bindingContract(gsx, { markdown, target, media }) {
  const cases = {};
  for (const [label, items] of [['absent', undefined], ['empty', []], ['emptyIterable', new Set()]]) {
    const json = gsx.projectJSON(markdown, target, { items }, media);
    cases[label] = { bytes: Buffer.byteLength(json), sha256: hash(json) };
  }
  const items = Array(1024).fill({ id: 'm0000', format: 'image' });
  for (const [key, last] of [['badId', { id: 'bad id', format: 'image' }],
    ['badFormat', { id: 'm0000', format: 'bad' }]]) {
    for (const name of [target, 'unknown']) {
      try {
        gsx.projectJSON(markdown, name, { items: [...items, last] }, media);
      } catch (error) {
        cases[`${key}:${name}`] = error.message;
        continue;
      }
      throw new Error(`expected refusal for ${key}:${name}`);
    }
  }
  return cases;
}

function bindingArtifact(record) {
  const { sourceCommit, tarball, sha256 } = JSON.parse(readFileSync(record, 'utf8'));
  if (typeof sourceCommit !== 'string' || !/^[0-9a-f]{40}$/.test(sourceCommit) ||
      typeof tarball !== 'string' || !tarball || typeof sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(sha256)) {
    throw new Error('binding artifact record requires sourceCommit, tarball and sha256');
  }
  const archive = resolve(dirname(record), tarball);
  if (hash(readFileSync(archive)) !== sha256) throw new Error('binding artifact tarball digest mismatch');

  const wasm = join(dirname(resolve(glue)), 'gsx.wasm');
  const memberDigest = (member, installed) => {
    const expected = execFileSync('tar', ['-xOf', archive, `package/${member}`], { maxBuffer: 1 << 24 });
    const actual = readFileSync(installed);
    if (!actual.equals(expected)) throw new Error(`installed ${member} differs from binding artifact`);
    return hash(actual);
  };
  return {
    sourceCommit, tarball: basename(archive), tarballSha256: sha256,
    esmSha256: memberDigest('gsx.js', glue), wasmSha256: memberDigest('gsx.wasm', wasm),
    gzip9Bytes: gzip9Bytes(wasm)
  };
}

async function bindingProfile() {
  if (out === undefined || args['binding-artifact'] === undefined) {
    throw new Error('--binding-profile requires a report path and --binding-artifact <record.json>');
  }
  const artifact = bindingArtifact(args['binding-artifact']);
  const inputs = bindingInputs();
  const selected = args['binding-rows']?.split(',');
  const workloads = inputs.rows.filter(({ id }) => !selected || selected.includes(id));
  if (selected && workloads.length !== selected.length) throw new Error('unknown or duplicate binding profile row');
  const extra = args['binding-extra'];
  const cold = Array.from({ length: extra ? 0 : 50 }, () => {
    const start = nanoseconds();
    const sample = child(['--binding-child', 'cold']);
    return { ...sample, childElapsedNs: elapsed(start) };
  });
  const { load } = await packageModule();
  const gsx = await load();
  const rows = workloads.map((row) => {
    const raw = bindingCall(gsx, row, false);
    const typed = bindingCall(gsx, row, true);
    const json = raw();
    const heavy = row.id.startsWith('references');
    return { id: row.id, inputBytes: Buffer.byteLength(row.markdown), inputUnits: row.markdown.length,
      inputSha256: hash(row.markdown), outputBytes: Buffer.byteLength(json), outputSha256: hash(json),
      raw: sampleCalls(raw, heavy), typed: sampleCalls(typed, heavy), decode: sampleCalls(() => JSON.parse(json)) };
  });
  const selection = {};
  const memory = {};
  for (const mode of ['retention-raw', 'retention-typed', 'references-raw', 'references-typed']) {
    if (!selected || (extra && (mode.startsWith('retention') || selected.includes('references-parse')))) {
      memory[mode] = child(['--binding-child', mode]);
    }
  }
  for (const id of ['typical-parse', 'publication', 'url-fit', 'thread-80-parts']) {
    if (!selected || selected.includes(id)) memory[`${id}-raw`] = child(['--binding-child', `${id}-raw`]);
  }
  for (const length of !selected || extra ? [1024, 1025] : []) {
    for (const form of ['array', 'iterable']) {
      let yielded = 0;
      const call = selectionCall(gsx, inputs.selection, length, form === 'iterable', () => yielded++);
      const json = call();
      if (form === 'iterable' && yielded !== length) throw new Error('incomplete item iteration');
      const key = `items-${length}-${form}`;
      selection[key] = { yielded: form === 'iterable' ? yielded : null,
        outputBytes: Buffer.byteLength(json), outputSha256: hash(json),
        samples: sampleCalls(selectionCall(gsx, inputs.selection, length, form === 'iterable')) };
      memory[key] = child(['--binding-child', key]);
    }
  }
  writeFileSync(out, `${JSON.stringify({
    artifact: { ...artifact, version: gsx.VERSION },
    driver: { checkoutCommit: git('rev-parse', 'HEAD'),
      sha256: hash(readFileSync(import.meta.filename)),
      inputsSha256: hash(`${JSON.stringify(inputs)}\n`) },
    environment: environment(),
    cold, rows, selection, memory, contract: bindingContract(gsx, inputs.selection)
  })}\n`);
}

async function loadParse() {
  const { load } = await packageModule();
  const module = await load();
  return (markdown) => module.parse(markdown);
}

function stats(samples) {
  const sorted = samples.toSorted((a, b) => a - b);
  const at = (q) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  const round = (value) => Math.round(value * 1000) / 1000;
  return { median: round(at(0.5)), p95: round(at(0.95)), min: round(sorted[0]), samples: samples.length };
}

function measure(fn, budget) {
  fn();
  globalThis.gc?.();
  const samples = [];
  const started = performance.now();
  while (samples.length < 3 || (performance.now() - started < budget && samples.length < 100)) {
    const start = performance.now();
    fn();
    samples.push(performance.now() - start);
  }
  return stats(samples);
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

function child(flags) {
  const result = spawnSync(process.execPath, ['--expose-gc', import.meta.filename, glue, ...flags], {
    encoding: 'utf8',
    maxBuffer: 1 << 20
  });
  if (result.status !== 0) {
    throw new Error(`child ${flags.join(' ')} failed: ${result.stderr}`);
  }
  return JSON.parse(result.stdout);
}

function git(...command) {
  return execFileSync('git', command, { cwd: repo, encoding: 'utf8' }).trim();
}

async function main() {
  const budget = Number(args.budget);
  const { typical, cases } = loadCases();
  const parse = await loadParse();
  const cold = Array.from({ length: 5 }, () => child(['--binding-child', 'cold']));
  const results = [
    {
      id: 'typical',
      group: 'typical',
      documents: typical.length,
      units: typical.reduce((sum, markdown) => sum + markdown.length, 0),
      outcome: 'accepted',
      parse: measure(() => typical.forEach(parse), budget),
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
      parse: measure(() => outcome(parse, c.markdown), budget),
      memory: child(['--child-memory', c.id])
    });
  }
  const wasm = join(dirname(resolve(glue)), 'gsx.wasm');
  const report = {
    reference: {
      implementation: 'gsx-wasm',
      commit: git('rev-parse', 'HEAD'),
      dirty: git('status', '--porcelain', '--untracked-files=no') !== ''
    },
    environment: { ...environment(), date: new Date().toISOString() },
    budgetMs: budget,
    wasm: {
      bytes: readFileSync(wasm).length,
      gzip9Bytes: gzip9Bytes(wasm)
    },
    cold: {
      importMs: stats(cold.map(({ importNs, loadNs }) => (importNs + loadNs) / 1e6)),
      firstParseMs: stats(cold.map(({ firstParseNs }) => firstParseNs / 1e6))
    },
    results
  };
  writeFileSync(out, `${JSON.stringify(report, null, 2)}\n`);
}

if (args['binding-inputs']) {
  process.stdout.write(`${JSON.stringify(bindingInputs())}\n`);
} else if (glue === undefined) {
  throw new Error('usage: node bench.mjs <gsx.js> <report.json>');
} else if (args['binding-child']) {
  const mode = args['binding-child'];
  process.stdout.write(JSON.stringify(mode === 'cold' ? await bindingCold() : await bindingMemory(mode)));
} else if (args['binding-profile']) {
  await bindingProfile();
} else if (args['child-memory'] !== undefined) {
  await childMemory(args['child-memory']);
} else {
  await main();
}
