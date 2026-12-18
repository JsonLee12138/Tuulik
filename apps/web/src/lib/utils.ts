import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export type DataPrimitive = string | number | boolean | Date | Blob | null | undefined;

export interface DataRecord {
  [key: string]: DataValue;
}

export type DataValue = DataPrimitive | ReadonlyArray<DataValue> | DataRecord;

/**
 * Type guard narrowing an arbitrary value to `string`.
 */
export function isString(value: unknown): value is string {
  return typeof value === "string";
}

/**
 * Type guard narrowing an arbitrary value to finite `number`.
 */
export function isNumber(value: unknown): value is number {
  return typeof value === "number" && !Number.isNaN(value);
}

/**
 * Type guard narrowing an arbitrary value to `boolean`.
 */
export function isBoolean(value: unknown): value is boolean {
  return typeof value === "boolean";
}

/**
 * Type guard narrowing an arbitrary value to a non-null plain object record.
 */
export function isDataRecord(value: unknown): value is DataRecord {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Type guard narrowing an arbitrary value to an invocable function.
 */
export function isFunction(value: unknown): value is (...args: never[]) => void {
  return typeof value === "function";
}

/**
 * Combines and deduplicates Tailwind CSS class names.
 */
export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}
