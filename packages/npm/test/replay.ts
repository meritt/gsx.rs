import { load, ParseError, type Facts, type Target, type TargetField, type When } from '@meritt/gsx-wasm';
import type { ExpectedWhen } from './schema-when.js';

type AssertNever<T extends never> = T;
type MissingWhen = AssertNever<Exclude<ExpectedWhen, When>>;
type ExtraWhen = AssertNever<Exclude<When, ExpectedWhen>>;
type NoArgParseError = AssertNever<Extract<typeof ParseError, new () => ParseError>>;

new ParseError({ code: 'MARKDOWN_INVALID_TEXT', range: [3, 4], details: { codePoint: 0 } });

declare module '@meritt/gsx-wasm' {
  interface Target {
    editorBounds?: readonly [width: number, height: number];
  }
}

function displayName(target: Readonly<Target>): string {
  return target.name;
}

const gsx = await load();
const targets = gsx.targets();
const target = targets[0]!;
targets.map(displayName);

const sortedCodes: string[] = target.codes.toSorted();
sortedCodes.push('CUSTOM_CODE');
const resolved = await Promise.all(target.codes);
resolved.push('EDITOR_LOCAL');
const settled = await Promise.allSettled(target.codes);
settled.map((result) => result.status);

const copy = structuredClone(target);
copy.codes.push('EDITOR_LOCAL');
copy.fields[0]!.required = false;
const owned: Target = structuredClone(target);
owned.name = 'preview';
owned.codes.push('EDITOR_LOCAL');
owned.editorBounds = [320, 240];

const plain = targets.find(({ name }) => name === 'x-plain')!;
const media = plain.features.find(({ feature }) => feature === 'media')!;
const duplicate = media.conditions.find(({ when }) => when === 'duplicate')!;

function previewCondition(when: When, reason: string): typeof duplicate {
  return { ...duplicate, when, reason };
}

previewCondition(duplicate.when, 'editor_local');

// @ts-expect-error
targets.push(target);
// @ts-expect-error
target.name = 'x-plain';

const customField: TargetField = { name: 'text', required: false, media: 'any' };
customField.required = true;

const facts: Facts = {};
facts.maxCharacters = 10;
const projection = gsx.project('Example', 'x-plain', facts);
projection.fields.reverse();
for (const field of projection.fields) {
  field.text = field.text.trim();
}
