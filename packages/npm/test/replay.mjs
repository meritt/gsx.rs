import { strict as assert } from 'node:assert';
import { createReadStream, createWriteStream, readFileSync } from 'node:fs';
import { pipeline } from 'node:stream/promises';
import { ParseError, VersionError, load } from '@meritt/gsx-wasm';

const [out, ...files] = process.argv.slice(2);

if (!out || files.length === 0) {
  console.error('usage: replay.mjs <out.jsonl> <corpus.jsonl>...');
  process.exit(2);
}

const gsx = await load();
const names = gsx.targets().map(({ name }) => name);

if (ParseError !== gsx.ParseError || VersionError !== gsx.VersionError) {
  throw new Error('top-level ParseError and VersionError must match load() exports');
}

try {
  await load(new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]));
  throw new Error('load() accepted a module without version export');
} catch (error) {
  if (!(error instanceof VersionError)) throw error;
}

const wasmUrl = new URL(import.meta.resolve('@meritt/gsx-wasm/gsx.wasm'));
const wasmBytes = readFileSync(wasmUrl);
const wasmModule = new WebAssembly.Module(wasmBytes);
const imports = Object.create(null);
for (const { module, name } of WebAssembly.Module.imports(wasmModule)) {
  (imports[module] ??= Object.create(null))[name] = () => {};
}
const { exports: { project } } = new WebAssembly.Instance(wasmModule, imports);
const v033ProjectImporter = new WebAssembly.Module(Buffer.from(
  'AGFzbQEAAAABKAFgIH9/f39/f39/f39/f39/fHx8fHx/f39/f39/f39/f39/BH9/f38CDwEDZ3N4B3Byb2plY3QAAA==', 'base64'
));
new WebAssembly.Instance(v033ProjectImporter, { gsx: { project } });

const fallback = await load(new Response(wasmBytes, { headers: { 'content-type': 'application/octet-stream' } }));
if (fallback.VERSION !== gsx.VERSION) {
  throw new Error('compileStreaming fallback failed');
}
try {
  await load(new Response('missing', { status: 404 }));
  throw new Error('load() accepted an HTTP 404 response');
} catch (error) {
  if (!(error instanceof TypeError) || !error.message.includes('HTTP 404')) throw error;
}

if (
  names.length === 0 ||
  !Object.isFrozen(gsx.targets()) ||
  !Object.isFrozen(gsx.targets()[0]) ||
  !Object.isFrozen(gsx.targets()[0].limits) ||
  !Object.isFrozen(gsx.targets()[0].media.formats)
) {
  throw new Error(`targets() lists ${names}`);
}

const catalogTarget = gsx.targets()[0];
const catalogField = catalogTarget.fields[0];
const owned = structuredClone(catalogTarget);
owned.name = 'preview';
owned.codes.push('EDITOR_LOCAL');
owned.fields[0].required = !catalogField.required;
assert.notEqual(catalogTarget.name, owned.name);
assert.equal(owned.codes.at(-1), 'EDITOR_LOCAL');
assert.equal(catalogTarget.codes.includes('EDITOR_LOCAL'), false);
assert.notEqual(owned.fields[0].required, catalogField.required);
assert.throws(() => catalogTarget.codes.push('EDITOR_LOCAL'), TypeError);
assert.throws(() => { catalogField.required = !catalogField.required; }, TypeError);

if (gsx.isMediaId('a\ud800') || gsx.isMediaId('\udc00a')) {
  throw new Error('isMediaId accepts a lone surrogate');
}

try {
  gsx.isMediaId(1);
  throw new Error('isMediaId accepts a number');
} catch (error) {
  if (!(error instanceof TypeError)) throw error;
}

if (gsx.isMediaId('a'.repeat(1e7))) {
  throw new Error('isMediaId accepts an ID over the byte limit');
}

for (const text of ['a'.repeat(262145), 'a\ud800']) {
  try {
    gsx.projectJSON(text, 'no-such-target');
    throw new Error(`projectJSON accepts an unknown target for ${text.length} units`);
  } catch (error) {
    if (!error.message.startsWith('unknown target')) throw error;
  }
}

try {
  gsx.projectJSON('', 'telegram-html-rich', { items: [{ id: 'x"/><img src="media:evil', format: 'image' }] });
  throw new Error('projectJSON accepts an item ID outside the media ID rule');
} catch (error) {
  if (error.message !== 'item 0 id is not a media ID') throw error;
}

const item = { id: 'a', format: 'image' };
const one = gsx.projectJSON('', 'x-plain', { items: [item] });
const long = Array(1025).fill(item);
long[Symbol.iterator] = function* () { yield item; };
assert.equal(gsx.projectJSON('', 'x-plain', { items: long }), one);
const shrinking = Array(1025).fill(item);
Object.defineProperty(shrinking, 0, { get() { shrinking.length = 1; return item; } });
assert.equal(gsx.projectJSON('', 'x-plain', { items: shrinking }), one);
const growing = [{ ...item, get id() {
  if (growing.length === 1) growing.push(...Array(1026).fill(item));
  return 'bad id';
} }];
assert.throws(() => gsx.projectJSON('\ud800', 'x-plain', { items: growing }), { message: 'items has 1027 entries, over 1024' });
assert.throws(() => gsx.projectJSON('\ud800', 'missing', { items: growing }), { message: 'unknown target "missing"' });
assert.throws(() => gsx.projectJSON('x'.repeat(262145), 'x-plain', { items: growing, title: 'x'.repeat(65537) }), {
  message: 'items has 1027 entries, over 1024',
});
const oversized = Array(1024).fill(item).concat({ id: 42, format: 'image' });
assert.throws(() => gsx.projectJSON('', 'missing', { items: oversized }), {
  name: 'TypeError', message: 'facts.items id must be a well-formed string',
});
assert.throws(() => gsx.projectJSON(42, 'missing', { items: growing }), { name: 'TypeError', message: 'text must be a string' });
const selection = (items) => gsx.projectJSON('::media{id="a"}', 'x-plain', { items }, [{ id: 'a' }]);
assert.equal(selection([]), selection(new Set()));
assert.notEqual(selection([]), selection(undefined));
assert.equal(gsx.projectJSON('', 'x-plain', { items: [item] }), one);

const patterns = ['', 'u', 'v'].map((flags) => new RegExp(gsx.MEDIA_ID_PATTERN, flags));

function mediaRule({ mediaRule, mediaId }) {
  if (mediaRule) {
    return JSON.stringify({
      mediaIdMaxBytes: gsx.MEDIA_ID_MAX_BYTES,
      mediaGroupMin: gsx.MEDIA_GROUP_MIN,
      mediaGroupMax: gsx.MEDIA_GROUP_MAX,
      mediaIdPattern: gsx.MEDIA_ID_PATTERN,
    });
  }

  const valid = gsx.isMediaId(mediaId);

  if (patterns.some((pattern) => pattern.test(mediaId) !== valid)) {
    throw new Error(`MEDIA_ID_PATTERN and isMediaId differ for ${JSON.stringify(mediaId)}`);
  }

  return JSON.stringify(valid);
}

async function* records() {
  for (const file of files) {
    let header = true;
    let pending = '';
    for await (const chunk of createReadStream(file, { encoding: 'utf8' })) {
      const lines = chunk.split('\n');
      lines[0] = pending + lines[0];
      pending = lines.pop();
      for (const line of lines) {
        if (header) header = false;
        else if (line) yield JSON.parse(line);
      }
    }
    if (!header && pending) yield JSON.parse(pending);
  }
}

async function* replay() {
  for await (const record of records()) {
    if (record.targets) {
      yield JSON.stringify({ targets: gsx.targets() }) + '\n';
      continue;
    }

    if ('mediaRule' in record || 'mediaId' in record) {
      yield mediaRule(record) + '\n';
      continue;
    }

    const { markdown, media, target, facts } = record;
    let json;

    try {
      json = target ? gsx.projectJSON(markdown, target, facts, media) : gsx.parseJSON(markdown, media);
    } catch (error) {
      if (!target) throw error;
      yield JSON.stringify({ refused: error.message }) + '\n';
      continue;
    }

    const wire = JSON.parse(json);

    try {
      if (target) {
        const { diagnostics } = gsx.project(markdown, target, facts, media);
        if (!wire.projection) throw new Error(`project returned a projection for ${json}`);
        if (JSON.stringify(diagnostics) !== JSON.stringify(gsx.parse(markdown, media).diagnostics)) {
          throw new Error(`project diagnostics differ from parse for ${json}`);
        }
      } else {
        gsx.parse(markdown, media);
        if (!wire.document) throw new Error(`parse returned a document for ${json}`);
      }
    } catch (error) {
      if (!(error instanceof gsx.ParseError) || error.code !== wire.error?.code) throw error;
    }

    yield json + '\n';

    if (!target) {
      const serialized = gsx.serializeJSON(markdown, media);
      const wire = JSON.parse(serialized);

      try {
        if (gsx.serialize(markdown, media) !== wire.serialized) throw new Error(`serialize differs for ${serialized}`);
      } catch (error) {
        if (!(error instanceof gsx.ParseError) || error.code !== wire.error?.code) throw error;
      }

      yield serialized + '\n';
    }
  }
}

await pipeline(replay(), createWriteStream(out));
