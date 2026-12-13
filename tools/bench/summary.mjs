import { readFileSync, writeFileSync } from 'node:fs';

const [input, output] = process.argv.slice(2);
if (input === undefined || output === undefined) {
  throw new Error('usage: node summary.mjs <report.json> <report.md>');
}
const report = JSON.parse(readFileSync(input, 'utf8'));
const ms = (value) => value > 0 && value < 0.01 ? value.toFixed(6)
  : value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(2);
const mib = (kib) => (kib / 1024).toFixed(1);
const row = (cells) => `| ${cells.join(' | ')} |`;

function checkTiming(name, timing) {
  if (
    timing?.unit !== 'ms' || typeof timing.observation !== 'string' || !timing.observation.trim() ||
    !Number.isSafeInteger(timing.samples) || timing.samples < 1 ||
    ![timing.min, timing.median, timing.p95].every(Number.isFinite) ||
    timing.p95Index !== Math.floor(0.95 * timing.samples) || typeof timing.p95IsMax !== 'boolean'
  ) {
    throw new Error(`Incomplete or invalid latency statistics for ${name}`);
  }
}

function percentile({ p95, p95Index, samples, p95IsMax }) {
  if (p95Index === samples - 1) return `${ms(p95)} (max)`;
  return p95IsMax ? `${ms(p95)} (tied max)` : ms(p95);
}

const native = report.reference.implementation === 'gsx-native';
if (!native) {
  checkTiming('cold.importMs', report.cold?.importMs);
  checkTiming('cold.firstParseMs', report.cold?.firstParseMs);
}
for (const result of report.results) {
  checkTiming(`${result.id}.parse`, result.parse);
  if (result.serialize !== undefined) checkTiming(`${result.id}.serialize`, result.serialize);
  if (result.projections !== undefined) {
    for (const target of report.targets) {
      checkTiming(`${result.id}.projections.${target}`, result.projections?.[target]);
    }
  }
}
const requestedHeap = report.results.some((result) => result.memory.peakRequestedBytes !== undefined);
const { reference, environment } = report;
const source = reference.commit?.trim() || 'unknown source';
const state = reference.dirty === true ? ' (dirty)' : reference.dirty === false ? '' : ' (status unknown)';
const cpu = environment.cpu?.trim() || 'unavailable';
const versions = [environment.rustc, reference.cargo];
if (reference.criterion) versions.push(`Criterion ${reference.criterion}`);
if (report.criterion?.quick) versions.push('quick mode (warm-up skipped)');
if (environment.node) versions.push(`Node.js ${environment.node}`);
if (environment.v8) versions.push(`V8 ${environment.v8}`);
if (reference.wasmBindgen) versions.push(`wasm-bindgen ${reference.wasmBindgen}`);
if (reference.binaryen) versions.push(`Binaryen ${reference.binaryen}`);
const lines = [
  `${native ? 'gsx native' : 'gsx Wasm'} ${source}${state}, ${environment.date.slice(0, 10)}`,
  '',
  `${environment.platform}, CPU ${cpu}, available parallelism ${environment.availableParallelism ?? 'unavailable'}`,
  '',
  `Profile ${reference.profile ?? 'unknown'}, ${versions.filter(Boolean).join(', ')}`,
  ''
];
if (reference.inputsSha256) {
  lines.push(row(['File', 'SHA-256']), row(['---', '---']));
  for (const [file, digest] of Object.entries({ ...reference.inputsSha256, ...reference.artifactsSha256 })) {
    lines.push(row([file, digest]));
  }
  if (reference.archiveSha256) lines.push(row(['npm archive', reference.archiveSha256]));
  lines.push('');
}
if (report.wasm !== undefined) {
  const { bytes, gzip9Bytes } = report.wasm;
  const budget = reference.wasmGzipBudgetBytes;
  let size = `gsx.wasm: ${bytes} bytes, ${gzip9Bytes} in gzip -9`;
  if (budget !== undefined) {
    const remaining = budget - gzip9Bytes;
    size += `, budget ${budget}, ${Math.abs(remaining)} bytes ${remaining < 0 ? 'over' : 'remaining'}`;
  }
  lines.push(`${size}.`, '');
}
lines.push(
  'Each series uses the zero-based p95 index floor(0.95 × n). With up to 20 observations this selects the maximum (max). A lower index can tie the maximum before rounding (tied max). Use longer series to assess tail latency.',
  ''
);
if (report.cold !== undefined) {
  lines.push('Cold start', '', row(['Observation', 'n', 'Median, ms', 'p95, ms']), row(['---', '---:', '---:', '---:']));
  for (const timing of Object.values(report.cold)) {
    lines.push(row([timing.observation, timing.samples, ms(timing.median), percentile(timing)]));
  }
  lines.push('');
}
if (report.memory) {
  lines.push(report.memory, '');
}
if (report.lifetime) {
  const { inputs, method, memory, capacity, runs, warmUpCycles } = report.lifetime;
  const label = (run) => [run.mode, run.retain ? `retain (${run.held})` : 'release'];
  const medianMs = (values) => values.length ? ms(values.toSorted((a, b) => a - b)[Math.floor(values.length / 2)]) : '-';
  lines.push(
    'Installed Wasm lifetime', '',
    `Short and large inputs are ${inputs.map(({ id, units }) => `${id} (${units} UTF-16 units)`).join(' and ')}. ${method}`, '',
    `Times in ms. Startup and the first short parse are single observations. Later columns show medians for cycles ${warmUpCycles + 1} through ${runs[0].steps.at(-1).cycle}. Every fresh parse is the first on its instance.`, '',
    row(['Instance', 'Results', 'Import', 'Resolve + read', 'Compile', 'First load', 'First short', 'Later load', 'Short', 'Large', 'Short again']),
    row(['---', '---', '---:', '---:', '---:', '---:', '---:', '---:', '---:', '---:', '---:'])
  );
  for (const run of runs) {
    const later = run.steps.filter((step) => step.cycle > warmUpCycles);
    const parse = (phase) => medianMs(later.filter((step) => step.phase === phase).map((step) => step.parseMs));
    lines.push(row([
      ...label(run), ms(run.importMs), ms(run.readMs), ms(run.compileMs),
      ms(run.steps[0].loadMs), ms(run.steps[0].parseMs),
      medianMs(later.map((step) => step.loadMs).filter((value) => value !== null)),
      parse('short'), parse('large'), parse('shortAgain')
    ]));
  }
  lines.push(
    '', capacity, '',
    row(['Instance', 'Results', 'Linear bytes, first short / large / short', 'Linear bytes, last short / large / short']),
    row(['---', '---', '---:', '---:'])
  );
  for (const run of runs) {
    const bytes = run.linearMemoryBytes;
    lines.push(row([...label(run), bytes?.slice(0, 3).join(' / ') ?? 'unavailable', bytes?.slice(-3).join(' / ') ?? 'unavailable']));
  }
  lines.push(
    '', memory, '',
    'MiB after compilation, after the final short parse in each cycle, then after clearing results and dropping the API. JSON includes every step.', '',
    row(['Instance', 'Results', 'Metric', 'Ready', 'Successive cycles', 'Cleared', 'Dropped']),
    row(['---', '---', '---', '---:', '---', '---:', '---:'])
  );
  for (const run of runs) {
    const ends = run.steps.filter((step) => step.phase === 'shortAgain');
    for (const [name, key, divisor] of [
      ['RSS', 'rssBytes', 1024], ['Peak RSS', 'maxRssKiB', 1],
      ['JS heap used', 'heapUsedBytes', 1024], ['JS heap total', 'heapTotalBytes', 1024]
    ]) {
      const size = (sample) => sample[key] === null ? '-' : mib(sample[key] / divisor);
      const cycles = ends.map((step) => size(step.memory)).join(', ');
      lines.push(row([...label(run), name, size(run.ready), cycles, size(run.cleared), size(run.dropped)]));
    }
  }
  lines.push('');
}
if (report.installed) {
  lines.push(
    'Installed @meritt/gsx-wasm',
    '',
    'Case names describe projection. Serialization uses the same input without a target. Wire bytes count the raw JSON envelope in UTF-8. Text bytes count the serialized string or emitted fields across all parts, counting the first part once.',
    '',
    row(['Case', 'Source', 'Target', 'Facts', 'Input bytes', 'Serialize wire / text bytes', 'Project wire / text bytes', 'Emitted / limit per part', 'Change']),
    row(['---', '---', '---', '---', '---:', '---:', '---:', '---', '---'])
  );
  for (const { id, source, target, facts, inputBytes, serialize, project } of report.installed) {
    const measured = project.measurements.map((group) =>
      group.map((m) => `${m.value}/${m.maximum} ${m.unit}`).join(', ')).join('<br>');
    const changes = project.changes.map(({ reason, truncated }) =>
      truncated ? `${reason} from ${truncated.value} ${truncated.unit}` : reason);
    lines.push(row([
      id, source, target, JSON.stringify(facts), inputBytes,
      `${serialize.wireBytes} / ${serialize.textBytes}`, `${project.wireBytes} / ${project.textBytes}`,
      measured, changes.join(', ') || 'none'
    ]));
  }
  lines.push(
    '',
    report.preparation.installed,
    '',
    'Cells show median / p95 in ms (n observations). Typed calls include decoding. Decode times JSON.parse alone on the string returned by the raw method. JSON includes individual samples and first-call RSS.',
    '',
    row(['Case', 'Method', 'Import + load', 'First call', 'Warmed call', 'Decode']),
    row(['---', '---', '---:', '---:', '---:', '---:'])
  );
  for (const { id, serialize, project } of report.installed) {
    for (const operation of [serialize, project]) {
      for (const { method, importMs, firstMs, warmed } of [operation.raw, operation.typed]) {
        const cell = (timing) => {
          checkTiming(`${id}.${method}`, timing);
          return `${ms(timing.median)} / ${percentile(timing)} (n=${timing.samples})`;
        };
        lines.push(row([id, method, cell(importMs), cell(firstMs), cell(warmed),
          method.endsWith('JSON') ? cell(operation.decode) : '-']));
      }
    }
  }
  lines.push('');
}
lines.push(
  row(['Case', 'UTF-16 units', 'Outcome', 'Observation', 'n', 'Parse median, ms', 'p95, ms', native ? 'Peak heap +MiB' : 'Peak RSS +MiB']),
  row(['---', '---:', '---', '---', '---:', '---:', '---:', '---:'])
);
for (const result of report.results) {
  const perDocument = result.documents > 1 ? ` (${ms(result.parse.median / result.documents)} per document)` : '';
  lines.push(
    row([
      result.documents > 1 ? `${result.id} ×${result.documents}` : result.id,
      result.units,
      result.outcome,
      result.parse.observation,
      result.parse.samples,
      `${ms(result.parse.median)}${perDocument}`,
      percentile(result.parse),
      mib(result.memory.deltaKiB)
    ])
  );
}

const projected = (report.targets ?? []).length === 0 ? [] : report.results.filter((result) => result.projections);
const targetTable = (caption, cell) => {
  if (projected.length === 0) return;
  lines.push(
    '',
    caption,
    '',
    row(['Target', ...projected.map((result) => result.id)]),
    row(['---', ...projected.map(() => '---:')]),
    ...report.targets.map((target) => row([target, ...projected.map((result) => cell(result.projections[target]))]))
  );
};
if (projected.length > 0) {
  const { observation, unit } = projected[0].projections[report.targets[0]];
  targetTable(
    `${observation}. Cells show median / p95 in ${unit} (n observations). * marks results fitted to the limit.`,
    (timing) => `${ms(timing.median)}${timing.fitted ? '*' : ''} / ${percentile(timing)} (n=${timing.samples})`
  );
}
if (requestedHeap) {
  targetTable(
    'Projection peak requested MiB / allocation calls.',
    ({ memory }) => `${mib(memory.deltaKiB)} / ${memory.allocations}`
  );
}
const serialized = report.results.filter((result) => result.serialize);
if (serialized.length > 0) {
  lines.push(
    '',
    row(['Case', 'Observation', 'n', 'Serialize median, ms', 'p95, ms', 'Peak requested MiB', 'Allocation calls', 'Output bytes']),
    row(['---', '---', '---:', '---:', '---:', '---:', '---:', '---:'])
  );
  for (const { id, serialize } of serialized) {
    const { observation, samples, median, memory, bytes } = serialize;
    lines.push(row([id, observation, samples, ms(median), percentile(serialize), mib(memory.deltaKiB), memory.allocations, bytes]));
  }
}
writeFileSync(output, `${lines.join('\n')}\n`);
