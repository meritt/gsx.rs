const VERSION = '@VERSION@';
const FACT_MAX_ITEMS = Number('@FACT_MAX_ITEMS@');

export class ParseError extends Error {
  constructor({ code, range, details }) {
    super(range === null ? code : `${code} at ${range[0]}..${range[1]}`);
    this.name = 'ParseError';
    this.code = code;
    this.range = range;
    this.details = details;
  }
}

export class VersionError extends Error {
  constructor(found) {
    super(
      `gsx.wasm is ${found === undefined ? 'from another build' : `version ${found}`}, gsx.js is version ${VERSION}`
    );
    this.name = 'VersionError';
    this.expected = VERSION;
    this.found = found;
  }
}

function deepFreeze(value) {
  if (value !== null && typeof value === 'object' && !Object.isFrozen(value)) {
    Object.freeze(value);
    for (const entry of Object.values(value)) {
      deepFreeze(entry);
    }
  }

  return value;
}

export const load = (() => {

  function firstLoneSurrogate(text) {
    for (let i = 0; i < text.length; i++) {
      const unit = text.charCodeAt(i);

      if (unit >= 0xd800 && unit <= 0xdbff) {
        const next = text.charCodeAt(i + 1);

        if (next >= 0xdc00 && next <= 0xdfff) {
          i++;
          continue;
        }

        return i;
      }

      if (unit >= 0xdc00 && unit <= 0xdfff) {
        return i;
      }
    }

    return text.length;
  }

  function split(media) {
    const ids = [];
    const covers = [];

    for (const { id, cover } of media) {
      if (typeof id !== 'string' || !id.isWellFormed()) {
        throw new TypeError('media id must be a well-formed string');
      }

      if (cover != null && (typeof cover !== 'string' || !cover.isWellFormed())) {
        throw new TypeError('media cover must be a well-formed string, null or undefined');
      }

      ids.push(id);
      covers.push(cover ?? undefined);
    }

    return [ids, covers];
  }

  const KINDS = { __proto__: null, image: 1, video: 2, gif: 3, audio: 4 };
  const PLACEMENTS = { __proto__: null, post: 1, reel: 2, story: 3 };
  const OVERFLOWS = { __proto__: null, truncate: 0, thread: 1 };
  const FORMATS = { image: 0, gif: 1, video: 2, audio: 3 };
  const ITEMS_LISTED = 1;
  const VALIDATE_ONLY = 2;
  const EMPTY_ITEM_ARRAYS = [[], [], [], []];

  function mediaFacts(items) {
    const ids = [];
    const alts = [];
    const formats = [];
    const flags = [];
    let size = 0;

    for (const { id, format, alt = null, spoiler = false, inline = false } of items) {
      if (typeof id !== 'string' || !id.isWellFormed()) {
        throw new TypeError('facts.items id must be a well-formed string');
      }

      if (!Object.hasOwn(FORMATS, format)) {
        throw new TypeError("facts.items format must be 'image', 'gif', 'video' or 'audio'");
      }

      if (alt !== null && (typeof alt !== 'string' || !alt.isWellFormed())) {
        throw new TypeError('facts.items alt must be a well-formed string or null');
      }

      if (typeof spoiler !== 'boolean' || typeof inline !== 'boolean') {
        throw new TypeError('facts.items spoiler and inline must be booleans');
      }

      const native = FORMATS[format];
      if (size < FACT_MAX_ITEMS) {
        ids.push(id);
        alts.push(alt ?? undefined);
        formats.push(native);
        flags.push(Number(spoiler) | (Number(inline) << 1));
      } else if (size === FACT_MAX_ITEMS) {
        ids.length = 0;
        alts.length = 0;
        formats.length = 0;
        flags.length = 0;
      }
      size++;
    }

    if (size > FACT_MAX_ITEMS) return size;
    if (size === 0) return EMPTY_ITEM_ARRAYS;
    return [ids, Uint8Array.from(formats), alts, Uint8Array.from(flags)];
  }

  function count(value, name) {
    if (value == null) return undefined;

    if (!Number.isInteger(value) || value < 0 || value > 0xffffffff) {
      throw new RangeError(`${name} must be an integer from 0 to 2^32 - 1`);
    }

    return value;
  }

  function unwrap(json, key) {
    const result = JSON.parse(json);

    if (result.error) {
      throw new ParseError(result.error);
    }

    return result[key];
  }

  function bind(instance, instantiate) {
    const encoder = new TextEncoder();
    let { wasm, memory } = instance;
    let bytes = new Uint8Array(0);
    const units = wasm.documentUnits();
    const idBytes = wasm.mediaIdMaxBytes();

    function call(run) {
      if (!wasm) {
        ({ wasm, memory } = instantiate());
        bytes = new Uint8Array(0);
      }

      try {
        return run();
      } catch (error) {
        if (error.name !== 'Error') wasm = undefined;

        throw error;
      }
    }

    function input(size) {
      const at = wasm.input(size);
      bytes = new Uint8Array(memory.buffer, at, size);
    }

    function pass(text) {
      if (text.length > bytes.length) input(text.length);
      const { read, written } = encoder.encodeInto(text, bytes);
      if (read === text.length) return written;
      const remaining = text.slice(read);
      input(written + remaining.length * 3);
      return written + encoder.encodeInto(remaining, bytes.subarray(written)).written;
    }

    function apply(text, operation, target, refusedCount = 0) {
      if (typeof text !== 'string') {
        throw new TypeError('text must be a string');
      }

      if (refusedCount) return call(() => wasm.refusedItems(refusedCount, target));

      if (text.length > units) {
        return call(() => {
          if (target !== undefined) operation(0, VALIDATE_ONLY);
          return wasm.oversized(text.length, text.codePointAt(units - 1), target);
        });
      }

      if (!text.isWellFormed()) {
        const at = firstLoneSurrogate(text);
        return call(() => {
          if (target !== undefined) operation(0, VALIDATE_ONLY);
          return wasm.invalidText(at, text.charCodeAt(at), target);
        });
      }

      return call(() => operation(pass(text)));
    }

    function parseJSON(text, media = []) {
      const entries = split(media);

      return apply(text, (len) => wasm.parse(len, ...entries));
    }

    function serializeJSON(text, media = []) {
      const entries = split(media);

      return apply(text, (len) => wasm.serialize(len, ...entries));
    }

    function projectJSON(text, target, facts = {}, media = []) {
      if (typeof target !== 'string' || !target.isWellFormed()) {
        throw new TypeError('target must be a well-formed string');
      }

      const { title = null, targetUrl = null, spoilerText = null, entitiesAllowed = false, items = null } = facts;
      const mediaKind = facts.media;
      const kind = mediaKind == null ? 0 : KINDS[mediaKind];

      if (kind === undefined) {
        throw new TypeError("facts.media must be 'image', 'video', 'gif', 'audio', null or undefined");
      }

      const placement = facts.placement == null ? 0 : PLACEMENTS[facts.placement];

      if (placement === undefined) {
        throw new TypeError("facts.placement must be 'post', 'reel', 'story', null or undefined");
      }

      const overflow = facts.overflow == null ? 0 : OVERFLOWS[facts.overflow];

      if (overflow === undefined) {
        throw new TypeError("facts.overflow must be 'truncate', 'thread', null or undefined");
      }

      if (title !== null && (typeof title !== 'string' || !title.isWellFormed())) {
        throw new TypeError('facts.title must be a well-formed string or null');
      }

      if (targetUrl !== null && (typeof targetUrl !== 'string' || !targetUrl.isWellFormed())) {
        throw new TypeError('facts.targetUrl must be a well-formed string or null');
      }

      if (spoilerText !== null && (typeof spoilerText !== 'string' || !spoilerText.isWellFormed())) {
        throw new TypeError('facts.spoilerText must be a well-formed string or null');
      }

      if (typeof entitiesAllowed !== 'boolean') {
        throw new TypeError('facts.entitiesAllowed must be a boolean');
      }

      const entries = split(media);
      const described = mediaFacts(items ?? []);
      const limits = [
        count(facts.mediaCount, 'facts.mediaCount') ?? 0,
        placement,
        title ?? undefined,
        targetUrl ?? undefined,
        count(facts.maxCharacters, 'facts.maxCharacters'),
        count(facts.charactersReservedPerUrl, 'facts.charactersReservedPerUrl'),
        count(facts.captionLimit, 'facts.captionLimit'),
        count(facts.descriptionLimit, 'facts.descriptionLimit'),
        count(facts.hashtagLimit, 'facts.hashtagLimit'),
        spoilerText ?? undefined,
        overflow,
      ];

      const selection = items === null ? 0 : ITEMS_LISTED;
      const refusedCount = typeof described === 'number' ? described : 0;
      return apply(
        text,
        (len, flags = 0) => wasm.project(
          len, ...entries, target, kind, ...limits, entitiesAllowed, selection | flags, ...described
        ),
        target,
        refusedCount
      );
    }

    function isMediaId(id) {
      if (typeof id !== 'string') {
        throw new TypeError('id must be a string');
      }

      return id.length <= idBytes && call(() => wasm.isMediaId(pass(id)));
    }

    let listed;

    return {
      parse: (text, media) => unwrap(parseJSON(text, media), 'document'),
      parseJSON,
      serialize: (text, media) => unwrap(serializeJSON(text, media), 'serialized'),
      serializeJSON,
      project: (text, target, facts, media) => unwrap(projectJSON(text, target, facts, media), 'projection'),
      projectJSON,
      targets: () => (listed ??= deepFreeze(JSON.parse(call(() => wasm.targets())).targets)),
      isMediaId,
    };
  }

  function glue() {
    /* @glue */
    return wasm_bindgen;
  }

  async function compile(source) {
    if (source instanceof WebAssembly.Module) return source;
    if (typeof source === 'string') source = new URL(source, import.meta.url);
    if (source instanceof URL) {
      if (source.protocol === 'file:') {
        const fs = 'node:fs/promises';
        const { readFile } = await import(/* @vite-ignore */ fs);
        return WebAssembly.compile(await readFile(source));
      }
      source = fetch(source);
    }
    if (source instanceof Promise || (typeof Response === 'function' && source instanceof Response)) {
      const response = await source;
      if (typeof Response !== 'function' || !(response instanceof Response)) return WebAssembly.compile(response);
      if (!response.ok) throw new TypeError(`gsx.wasm request failed with HTTP ${response.status}`);
      const mime = (response.headers.get('content-type') ?? '').split(';')[0].trim().toLowerCase();
      if (mime === 'application/wasm' && typeof WebAssembly.compileStreaming === 'function') {
        return WebAssembly.compileStreaming(response);
      }
      return WebAssembly.compile(await response.arrayBuffer());
    }
    return WebAssembly.compile(source);
  }

  return async function load(source = new URL('./gsx.wasm', import.meta.url)) {
    const module = await compile(source);

    if (!WebAssembly.Module.exports(module).some(({ name }) => name === 'version')) {
      throw new VersionError(undefined);
    }

    function instantiate() {
      const wasm = glue();
      return { wasm, memory: wasm.initSync({ module }).memory };
    }

    let instance;

    try {
      instance = instantiate();
    } catch (error) {
      throw error instanceof WebAssembly.LinkError ? new VersionError(undefined) : error;
    }

    const found = instance.wasm.version();

    if (found !== VERSION) {
      throw new VersionError(found);
    }

    const { wasm } = instance;

    return Object.freeze({
      ...bind(instance, instantiate),
      VERSION,
      MEDIA_ID_MAX_BYTES: wasm.mediaIdMaxBytes(),
      MEDIA_ID_PATTERN: wasm.mediaIdPattern(),
      MEDIA_GROUP_MIN: wasm.mediaGroupMin(),
      MEDIA_GROUP_MAX: wasm.mediaGroupMax(),
      ParseError,
      VersionError,
    });
  };
})();
