"use client";

import * as React from "react";
import {
  isBoolean,
  isDataRecord,
  isFunction,
  isNumber,
  isString,
  type DataRecord,
} from "@/lib/utils";

export type OptionPrimitive = string | number | boolean;

export interface OptionFieldNames {
  label?: string;
  value?: string;
  disabled?: string;
  options?: string;
}

export interface OptionItem<TValue extends OptionPrimitive = OptionPrimitive> {
  label: React.ReactNode;
  value: TValue;
  disabled?: boolean;
  textLabel?: string;
}

export interface OptionGroup<TOption = OptionItem> {
  label: React.ReactNode;
  options: ReadonlyArray<TOption>;
}

export interface ZodEnumLike<TValue extends OptionPrimitive = OptionPrimitive> {
  readonly options: ReadonlyArray<TValue>;
  readonly enum?: Record<string, TValue>;
  readonly _zod?: {
    readonly def?: {
      readonly type?: string;
      readonly entries?: Record<string, TValue>;
    };
  };
}

export interface ZodLiteralLike<TValue extends OptionPrimitive = OptionPrimitive> {
  readonly values?: ReadonlySet<TValue>;
  readonly value?: TValue;
  readonly _zod?: {
    readonly def?: {
      readonly type?: string;
      readonly values?: ReadonlyArray<TValue>;
    };
  };
}

export interface ZodLiteralUnionLike<TValue extends OptionPrimitive = OptionPrimitive> {
  readonly options: ReadonlyArray<ZodLiteralLike<TValue>>;
  readonly _zod?: {
    readonly def?: {
      readonly type?: string;
    };
  };
}

export type ZodOptionsSchema<TValue extends OptionPrimitive = OptionPrimitive> =
  | ZodEnumLike<TValue>
  | ZodLiteralUnionLike<TValue>;

export type RawOptionEntry<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> = TValue | OptionItem<TValue> | OptionGroup<TValue | OptionItem<TValue> | TRaw> | TRaw;

export type OptionsInput<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> = ReadonlyArray<RawOptionEntry<TValue, TRaw>> | ZodOptionsSchema<TValue>;

export interface NormalizedOption<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> {
  key: string;
  label: React.ReactNode;
  textLabel: string;
  value: TValue;
  disabled: boolean;
  raw?: TRaw;
}

export interface NormalizedOptionGroup<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> {
  kind: "group";
  key: string;
  label: React.ReactNode;
  options: Array<NormalizedOption<TValue, TRaw>>;
}

export type NormalizedOptionEntry<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> = NormalizedOption<TValue, TRaw> | NormalizedOptionGroup<TValue, TRaw>;

export type OptionFilterFn<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> = (option: NormalizedOption<TValue, TRaw>, query: string) => boolean;

export type AsyncOptionsLoader<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> = (query: string) => Promise<OptionsInput<TValue, TRaw>>;

export interface UseOptionsSourceConfig<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> {
  options?: OptionsInput<TValue, TRaw>;
  loadOptions?: AsyncOptionsLoader<TValue, TRaw>;
  query?: string;
  enabled?: boolean;
  loading?: boolean;
  fieldNames?: OptionFieldNames;
  filterOption?: boolean | OptionFilterFn<TValue, TRaw>;
  searchDebounceMs?: number;
}

export interface UseOptionsSourceResult<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> {
  entries: Array<NormalizedOptionEntry<TValue, TRaw>>;
  flatOptions: Array<NormalizedOption<TValue, TRaw>>;
  allFlatOptions: Array<NormalizedOption<TValue, TRaw>>;
  optionByKey: Map<string, NormalizedOption<TValue, TRaw>>;
  optionByValue: Map<TValue, NormalizedOption<TValue, TRaw>>;
  loading: boolean;
  hasDataSource: boolean;
}

export function isOptionPrimitive(value: unknown): value is OptionPrimitive {
  return isString(value) || isNumber(value) || isBoolean(value);
}

export function isNormalizedOptionGroup<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(entry: NormalizedOptionEntry<TValue, TRaw>): entry is NormalizedOptionGroup<TValue, TRaw> {
  return "kind" in entry && entry.kind === "group";
}

function isZodLiteralCandidate(value: unknown): value is ZodLiteralLike {
  if (!isDataRecord(value)) {
    return false;
  }

  return "values" in value || "value" in value || "_zod" in value;
}

export function isZodOptionsSchema<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(value: OptionsInput<TValue, TRaw>): value is ZodOptionsSchema<TValue> {
  if (!isDataRecord(value) || !Array.isArray(value.options)) {
    return false;
  }

  const zodType =
    isDataRecord(value._zod) && isDataRecord(value._zod.def) ? value._zod.def.type : undefined;

  if (zodType === "enum") {
    return true;
  }

  if (zodType === "union" || zodType === "xor") {
    return value.options.length > 0 && value.options.every(isZodLiteralCandidate);
  }

  return "enum" in value;
}

function isReactElementWithChildren(
  node: React.ReactNode,
): node is React.ReactElement<{ children?: React.ReactNode }> {
  return React.isValidElement<{ children?: React.ReactNode }>(node);
}

export function extractPlainText(node: React.ReactNode, fallback = ""): string {
  if (isString(node)) {
    return node;
  }

  if (isNumber(node)) {
    return String(node);
  }

  if (Array.isArray(node)) {
    const joined = node.map((child) => extractPlainText(child, "")).join("");

    return joined || fallback;
  }

  if (isReactElementWithChildren(node)) {
    const childText = extractPlainText(node.props.children, "");

    return childText || fallback;
  }

  return fallback;
}

function extractLiteralValues(node: ZodLiteralLike): OptionPrimitive[] {
  if (node.values instanceof Set) {
    return Array.from(node.values).filter(isOptionPrimitive);
  }

  if (
    isDataRecord(node._zod) &&
    isDataRecord(node._zod.def) &&
    Array.isArray(node._zod.def.values)
  ) {
    return node._zod.def.values.filter(isOptionPrimitive);
  }

  if (isOptionPrimitive(node.value)) {
    return [node.value];
  }

  return [];
}

function isZodEnumSchema<TValue extends OptionPrimitive>(
  schema: ZodOptionsSchema<TValue>,
): schema is ZodEnumLike<TValue> {
  if (isDataRecord(schema._zod) && isDataRecord(schema._zod.def)) {
    return schema._zod.def.type === "enum";
  }

  return "enum" in schema;
}

function extractZodOptions<TValue extends OptionPrimitive>(
  schema: ZodOptionsSchema<TValue>,
): Array<{ label: string; value: TValue }> {
  if (!isZodEnumSchema(schema)) {
    const results: Array<{ label: string; value: TValue }> = [];

    for (const member of schema.options) {
      if (!isZodLiteralCandidate(member)) {
        continue;
      }

      for (const lit of extractLiteralValues(member)) {
        // SAFETY: `member` belongs to `ZodLiteralUnionLike<TValue>`, so its extracted primitive fits `TValue`.
        results.push({ label: String(lit), value: lit as TValue });
      }
    }

    return results;
  }

  const rawEntries =
    isDataRecord(schema._zod) &&
    isDataRecord(schema._zod.def) &&
    isDataRecord(schema._zod.def.entries)
      ? schema._zod.def.entries
      : isDataRecord(schema.enum)
        ? schema.enum
        : undefined;

  const labelByValue = new Map<OptionPrimitive, string>();

  if (rawEntries) {
    for (const [entryKey, entryVal] of Object.entries(rawEntries)) {
      if (isOptionPrimitive(entryVal) && !labelByValue.has(entryVal)) {
        labelByValue.set(entryVal, entryKey !== String(entryVal) ? entryKey : String(entryVal));
      }
    }
  }

  const results: Array<{ label: string; value: TValue }> = [];

  for (const val of schema.options) {
    if (!isOptionPrimitive(val)) {
      continue;
    }

    // SAFETY: Each primitive in `ZodEnumLike<TValue>.options` belongs to `TValue`.
    const typedVal = val as TValue;
    results.push({
      label: labelByValue.get(val) ?? String(val),
      value: typedVal,
    });
  }

  return results;
}

function allocateOptionKey(value: OptionPrimitive, usedKeys: Map<string, OptionPrimitive>): string {
  const baseKey = String(value);
  const existing = usedKeys.get(baseKey);

  if (existing === undefined || Object.is(existing, value)) {
    usedKeys.set(baseKey, value);

    return baseKey;
  }

  const tag = isNumber(value) ? "num" : isBoolean(value) ? "bool" : "str";
  let candidate = `${tag}:${baseKey}`;
  let suffix = 1;

  while (usedKeys.has(candidate) && !Object.is(usedKeys.get(candidate), value)) {
    candidate = `${tag}:${baseKey}:${suffix}`;
    suffix += 1;
  }

  usedKeys.set(candidate, value);

  return candidate;
}

function isReactNodeValue(val: unknown): val is React.ReactNode {
  return (
    val === null ||
    val === undefined ||
    isString(val) ||
    isNumber(val) ||
    isBoolean(val) ||
    Array.isArray(val) ||
    React.isValidElement(val)
  );
}

function buildNormalizedLeaf<TValue extends OptionPrimitive, TRaw>(
  rawEntry: RawOptionEntry<TValue, TRaw> | OptionPrimitive | DataRecord,
  fieldNames: OptionFieldNames | undefined,
  usedKeys: Map<string, OptionPrimitive>,
): NormalizedOption<TValue, TRaw> | null {
  if (isString(rawEntry) || isNumber(rawEntry) || isBoolean(rawEntry)) {
    // SAFETY: Primitive option entry is narrowed to `TValue` / `TRaw` matching caller's options array.
    const typedVal = rawEntry as TValue;
    const text = String(rawEntry);

    return {
      key: allocateOptionKey(rawEntry, usedKeys),
      label: text,
      textLabel: text,
      value: typedVal,
      disabled: false,
      // SAFETY: Raw entry for a primitive option is the primitive value itself.
      raw: rawEntry as TRaw,
    };
  }

  if (!isDataRecord(rawEntry)) {
    return null;
  }

  const valueField = fieldNames?.value ?? "value";
  const labelField = fieldNames?.label ?? "label";
  const disabledField = fieldNames?.disabled ?? "disabled";

  const rawValue = rawEntry[valueField];

  if (!isOptionPrimitive(rawValue)) {
    return null;
  }

  const rawLabel = rawEntry[labelField];
  const fallbackText = String(rawValue);

  const label: React.ReactNode = isReactNodeValue(rawLabel)
    ? (rawLabel ?? fallbackText)
    : fallbackText;

  const explicitTextLabel = isString(rawEntry.textLabel) ? rawEntry.textLabel : undefined;
  const textLabel = explicitTextLabel ?? extractPlainText(label, fallbackText);

  return {
    key: allocateOptionKey(rawValue, usedKeys),
    label,
    textLabel,
    // SAFETY: Record's value property was checked as `OptionPrimitive` and represents `TValue`.
    value: rawValue as TValue,
    disabled: Boolean(rawEntry[disabledField]),
    // SAFETY: Original option record matches caller's `TRaw` shape.
    raw: rawEntry as TRaw,
  };
}

export function normalizeOptionsInput<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(
  input: OptionsInput<TValue, TRaw> | undefined,
  fieldNames?: OptionFieldNames,
): Array<NormalizedOptionEntry<TValue, TRaw>> {
  if (!input) {
    return [];
  }

  const usedKeys = new Map<string, OptionPrimitive>();

  if (isZodOptionsSchema(input)) {
    const zodOpts = extractZodOptions(input);

    return zodOpts.map((opt) => ({
      key: allocateOptionKey(opt.value, usedKeys),
      label: opt.label,
      textLabel: opt.label,
      value: opt.value,
      disabled: false,
      raw: undefined,
    }));
  }

  const labelField = fieldNames?.label ?? "label";
  const optionsField = fieldNames?.options ?? "options";
  const normalized: Array<NormalizedOptionEntry<TValue, TRaw>> = [];

  for (let i = 0; i < input.length; i += 1) {
    const item = input[i];
    if (item === undefined) {
      continue;
    }

    if (isDataRecord(item) && Array.isArray(item[optionsField])) {
      const groupChildren: Array<NormalizedOption<TValue, TRaw>> = [];

      for (const child of item[optionsField]) {
        if (!isOptionPrimitive(child) && !isDataRecord(child)) {
          continue;
        }

        const leaf = buildNormalizedLeaf<TValue, TRaw>(child, fieldNames, usedKeys);

        if (leaf) {
          groupChildren.push(leaf);
        }
      }

      const rawGroupLabel = item[labelField];
      const groupLabel: React.ReactNode = isReactNodeValue(rawGroupLabel) ? rawGroupLabel : "";
      const groupText = extractPlainText(groupLabel, `group-${i}`);

      normalized.push({
        kind: "group",
        key: `group:${i}:${groupText}`,
        label: groupLabel,
        options: groupChildren,
      });
      continue;
    }

    const leaf = buildNormalizedLeaf<TValue, TRaw>(item, fieldNames, usedKeys);

    if (leaf) {
      normalized.push(leaf);
    }
  }

  return normalized;
}

export function flattenNormalizedEntries<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(
  entries: ReadonlyArray<NormalizedOptionEntry<TValue, TRaw>>,
): Array<NormalizedOption<TValue, TRaw>> {
  const flat: Array<NormalizedOption<TValue, TRaw>> = [];

  for (const entry of entries) {
    if (isNormalizedOptionGroup(entry)) {
      flat.push(...entry.options);
    } else {
      flat.push(entry);
    }
  }

  return flat;
}

export function filterNormalizedEntries<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(
  entries: ReadonlyArray<NormalizedOptionEntry<TValue, TRaw>>,
  query: string,
  filterOption?: boolean | OptionFilterFn<TValue, TRaw>,
): Array<NormalizedOptionEntry<TValue, TRaw>> {
  if (filterOption === false) {
    return [...entries];
  }

  const trimmed = query.trim();

  if (isFunction(filterOption)) {
    const predicate = filterOption;
    const filtered: Array<NormalizedOptionEntry<TValue, TRaw>> = [];

    for (const entry of entries) {
      if (isNormalizedOptionGroup(entry)) {
        const nextChildren = entry.options.filter((opt) => predicate(opt, trimmed));

        if (nextChildren.length > 0) {
          filtered.push({ ...entry, options: nextChildren });
        }
      } else if (predicate(entry, trimmed)) {
        filtered.push(entry);
      }
    }

    return filtered;
  }

  if (!trimmed) {
    return [...entries];
  }

  const lowerQuery = trimmed.toLowerCase();

  const matches = (opt: NormalizedOption<TValue, TRaw>) =>
    opt.textLabel.toLowerCase().includes(lowerQuery) ||
    String(opt.value).toLowerCase().includes(lowerQuery);

  const filtered: Array<NormalizedOptionEntry<TValue, TRaw>> = [];

  for (const entry of entries) {
    if (isNormalizedOptionGroup(entry)) {
      const nextChildren = entry.options.filter(matches);

      if (nextChildren.length > 0) {
        filtered.push({ ...entry, options: nextChildren });
      }
    } else if (matches(entry)) {
      filtered.push(entry);
    }
  }

  return filtered;
}

export function encodeOptionKey<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(
  value: TValue | null | undefined,
  optionByValue: Map<TValue, NormalizedOption<TValue, TRaw>>,
): string | null {
  if (value === null || value === undefined) {
    return null;
  }

  const matched = optionByValue.get(value);

  if (matched) {
    return matched.key;
  }

  return String(value);
}

export function decodeOptionKey<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(key: string, optionByKey: Map<string, NormalizedOption<TValue, TRaw>>): TValue;
export function decodeOptionKey<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(
  key: string | null | undefined,
  optionByKey: Map<string, NormalizedOption<TValue, TRaw>>,
): TValue | null;
export function decodeOptionKey<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(
  key: string | null | undefined,
  optionByKey: Map<string, NormalizedOption<TValue, TRaw>>,
): TValue | null {
  if (key === null || key === undefined) {
    return null;
  }

  const matched = optionByKey.get(key);

  if (matched) {
    return matched.value;
  }

  // SAFETY: Fallback key decoding preserves unmatched primitive keys when async options have not resolved yet.
  return key as TValue;
}

export function useOptionsSource<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>({
  options,
  loadOptions,
  query = "",
  enabled = true,
  loading = false,
  fieldNames,
  filterOption,
  searchDebounceMs = 250,
}: UseOptionsSourceConfig<TValue, TRaw>): UseOptionsSourceResult<TValue, TRaw> {
  const hasLoader = Boolean(loadOptions);
  const hasDataSource = options !== undefined || hasLoader;
  const loadOptionsRef = React.useRef(loadOptions);

  React.useLayoutEffect(() => {
    loadOptionsRef.current = loadOptions;
  });

  const [asyncState, setAsyncState] = React.useState<{
    items: OptionsInput<TValue, TRaw> | undefined;
    resolved: boolean;
    loading: boolean;
    cachedOptions: Array<NormalizedOption<TValue, TRaw>>;
  }>({ items: undefined, resolved: false, loading: false, cachedOptions: [] });

  const requestIdRef = React.useRef(0);
  const hasFetchedOnceRef = React.useRef(false);
  const lastFetchedQueryRef = React.useRef<string | null>(null);
  const fieldNamesRef = React.useRef(fieldNames);

  React.useLayoutEffect(() => {
    loadOptionsRef.current = loadOptions;
    fieldNamesRef.current = fieldNames;
  });

  React.useEffect(() => {
    if (!hasLoader) {
      hasFetchedOnceRef.current = false;
      lastFetchedQueryRef.current = null;

      return;
    }

    if (!enabled || lastFetchedQueryRef.current === query) {
      return;
    }

    let cancelled = false;
    const isInitial = !hasFetchedOnceRef.current;
    const delay = isInitial ? 0 : Math.max(0, searchDebounceMs);

    const timer = window.setTimeout(() => {
      const loader = loadOptionsRef.current;

      if (!loader || cancelled) {
        return;
      }

      hasFetchedOnceRef.current = true;
      lastFetchedQueryRef.current = query;
      const reqId = requestIdRef.current + 1;
      requestIdRef.current = reqId;
      setAsyncState((prev) => ({ ...prev, loading: true }));

      Promise.resolve(loader(query))
        .then((res) => {
          if (!cancelled && reqId === requestIdRef.current) {
            const loadedFlat = flattenNormalizedEntries(
              normalizeOptionsInput(res, fieldNamesRef.current),
            );

            setAsyncState((prev) => {
              const mergedMap = new Map<string, NormalizedOption<TValue, TRaw>>();

              for (const item of prev.cachedOptions) {
                mergedMap.set(item.key, item);
              }

              for (const item of loadedFlat) {
                mergedMap.set(item.key, item);
              }

              return {
                items: res,
                resolved: true,
                loading: false,
                cachedOptions: Array.from(mergedMap.values()),
              };
            });
          }
        })
        .catch(() => {
          if (!cancelled && reqId === requestIdRef.current) {
            setAsyncState((prev) => ({
              ...prev,
              items: prev.items ?? [],
              resolved: true,
              loading: false,
            }));
          }
        });
    }, delay);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [hasLoader, enabled, query, searchDebounceMs]);

  const rawSource = hasLoader ? (asyncState.resolved ? asyncState.items : options) : options;

  const baseEntries = React.useMemo(
    () => normalizeOptionsInput(rawSource, fieldNames),
    [rawSource, fieldNames],
  );

  const allFlatOptions = React.useMemo(() => flattenNormalizedEntries(baseEntries), [baseEntries]);

  const { optionByKey, optionByValue } = React.useMemo(() => {
    const byKey = new Map<string, NormalizedOption<TValue, TRaw>>();
    const byValue = new Map<TValue, NormalizedOption<TValue, TRaw>>();

    if (hasLoader) {
      for (const opt of asyncState.cachedOptions) {
        byKey.set(opt.key, opt);
        byValue.set(opt.value, opt);
      }
    }

    for (const opt of allFlatOptions) {
      byKey.set(opt.key, opt);
      byValue.set(opt.value, opt);
    }

    return { optionByKey: byKey, optionByValue: byValue };
  }, [hasLoader, asyncState.cachedOptions, allFlatOptions]);

  const entries = React.useMemo(
    () => filterNormalizedEntries(baseEntries, query, filterOption),
    [baseEntries, query, filterOption],
  );

  const flatOptions = React.useMemo(() => flattenNormalizedEntries(entries), [entries]);

  const isPendingInitialLoad =
    hasLoader && enabled && !asyncState.resolved && options === undefined;

  return {
    entries,
    flatOptions,
    allFlatOptions,
    optionByKey,
    optionByValue,
    loading: Boolean(loading || (hasLoader && (asyncState.loading || isPendingInitialLoad))),
    hasDataSource,
  };
}
