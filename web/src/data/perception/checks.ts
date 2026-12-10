/**
 * Strict field checks for the perception files, each failure naming the
 * file and the field. Shape is otherwise trusted to the generated contract.
 */
import type { PerceptionSpec } from '@/data/contract';
import { isObject, type JsonObject } from '@/data/feeds/jsonChecks';

export class PerceptionFileError extends Error {
  constructor(file: string, detail: string) {
    super(`${file}: ${detail}`);
    this.name = 'PerceptionFileError';
  }
}

export interface Checks {
  fail(detail: string): never;
  object(v: unknown, path: string): JsonObject;
  num(o: JsonObject, key: string, path: string): number;
  str(o: JsonObject, key: string, path: string): string;
  strings(o: JsonObject, key: string, path: string): string[];
  list(o: JsonObject, key: string, path: string): unknown[];
  numbers(v: unknown, length: number, path: string): number[];
}

export function checks(file: string): Checks {
  const fail = (detail: string): never => {
    throw new PerceptionFileError(file, detail);
  };
  return {
    fail,
    object(v, path) {
      if (!isObject(v)) fail(`${path} is not an object`);
      return v as JsonObject;
    },
    num(o, key, path) {
      const v = o[key];
      if (typeof v !== 'number' || !Number.isFinite(v)) fail(`${path}${key} is not a number`);
      return v as number;
    },
    str(o, key, path) {
      const v = o[key];
      if (typeof v !== 'string') fail(`${path}${key} is not a string`);
      return v as string;
    },
    strings(o, key, path) {
      const v = o[key];
      if (!Array.isArray(v) || v.some((x) => typeof x !== 'string'))
        fail(`${path}${key} is not a list of strings`);
      return v as string[];
    },
    list(o, key, path) {
      const v = o[key];
      if (!Array.isArray(v)) fail(`${path}${key} is not a list`);
      return v as unknown[];
    },
    numbers(v, length, path) {
      if (
        !Array.isArray(v) ||
        v.length !== length ||
        v.some((x) => typeof x !== 'number' || !Number.isFinite(x))
      )
        fail(`${path} is not a list of ${length} numbers`);
      return v as number[];
    },
  };
}

/** The model spec, with its integer counts as the contract's bigint (JSON carries numbers). */
export function parseSpec(c: Checks, data: unknown, path: string): PerceptionSpec {
  const o = c.object(data, path);
  const size = c.numbers(o.inputSize, 2, `${path}.inputSize`);
  return {
    model: c.str(o, 'model', `${path}.`),
    inputSize: [size[0] as number, size[1] as number],
    rateHz: c.num(o, 'rateHz', `${path}.`),
    int8: o.int8 === true,
    params: BigInt(Math.round(c.num(o, 'params', `${path}.`))),
    macs: BigInt(Math.round(c.num(o, 'macs', `${path}.`))),
    classes: c.strings(o, 'classes', `${path}.`),
    keypoints: c.strings(o, 'keypoints', `${path}.`),
    runtime: c.str(o, 'runtime', `${path}.`),
    // The model file's sha256; absent in files written before it was recorded.
    modelSha256: typeof o.modelSha256 === 'string' ? o.modelSha256 : null,
  };
}
