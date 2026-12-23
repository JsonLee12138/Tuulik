import { isDataRecord, isString, type DataRecord, type DataValue } from "@/lib/utils";

const A2UI_PROTOCOL_VERSION = "1.0";
const MAX_NESTING_DEPTH = 8;
const MAX_COMPONENTS_PER_SURFACE = 50;

const ALLOWED_COMPONENTS = new Set<string>([
  "Row",
  "Column",
  "List",
  "Card",
  "Divider",
  "Text",
  "Icon",
  "Button",
  "CheckBox",
  "ChoicePicker",
  "TextField",
  "Tabs",
  "DateTimeInput",
  "Slider",
  "Modal",
  "Badge",
  "StatusBadge",
  "EmailCard",
  "ActionConfirm",
  "RuleForm",
  "OtpChip",
]);

function componentTypeSnake(name: string): string {
  const snake = name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/[^A-Za-z0-9_]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .toLowerCase();

  if (!snake) {
    return "component";
  }

  return /^[0-9]/.test(snake) ? `item_${snake}` : snake;
}

function normalizeRawComponentId(raw: string): string {
  const cleaned = raw.trim().replace(/[^A-Za-z0-9_]+/g, "_");

  if (!cleaned) {
    return "component";
  }

  return /^[0-9]/.test(cleaned) ? `item_${cleaned}` : cleaned;
}

function isValidUax31AsciiId(id: string): boolean {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(id);
}

function isInlineComponentObj(val: unknown): val is DataRecord {
  return isDataRecord(val) && isString(val.component);
}

function normalizeUpdateComponents(
  components: readonly unknown[],
): { ok: true; components: DataRecord[] } | { ok: false; reason: string } {
  const flat: DataRecord[] = [];
  const usedIds = new Set<string>();
  const idMap = new Map<string, string>();
  const typeCounters = new Map<string, number>();

  const allocSemanticId = (compType: string): string => {
    const base = componentTypeSnake(compType);
    let count = typeCounters.get(base) ?? 0;

    while (true) {
      count += 1;
      typeCounters.set(base, count);
      const candidate = `${base}_${count}`;

      if (!usedIds.has(candidate)) {
        usedIds.add(candidate);

        return candidate;
      }
    }
  };

  const registerId = (rawId: string | undefined, compType: string): string => {
    const trimmed = rawId?.trim() ?? "";

    if (!trimmed) {
      return allocSemanticId(compType);
    }

    const existing = idMap.get(trimmed);

    if (existing) {
      return existing;
    }

    const base = normalizeRawComponentId(trimmed);
    let candidate = base;
    let suffix = 2;

    while (usedIds.has(candidate)) {
      candidate = `${base}_${suffix}`;
      suffix += 1;
    }

    usedIds.add(candidate);
    idMap.set(trimmed, candidate);

    return candidate;
  };

  const flattenNode = (
    raw: DataRecord,
    depth: number,
  ): { ok: true; id: string } | { ok: false; reason: string } => {
    if (depth > MAX_NESTING_DEPTH) {
      return { ok: false, reason: "A2UI component nesting depth exceeds limit" };
    }

    if (flat.length >= MAX_COMPONENTS_PER_SURFACE) {
      return { ok: false, reason: "A2UI surface exceeds maximum component count" };
    }

    const compName = raw.component;

    if (!isString(compName) || !ALLOWED_COMPONENTS.has(compName)) {
      const label = isString(compName) ? compName : JSON.stringify(compName);

      return { ok: false, reason: `disallowed component: ${label}` };
    }

    const nodeId = registerId(isString(raw.id) ? raw.id : undefined, compName);
    const slotIdx = flat.length;
    const node: DataRecord = {};
    flat.push(node);

    for (const [key, val] of Object.entries(raw)) {
      if (key === "id") {
        continue;
      }

      if (key === "child" || key === "trigger" || key === "content") {
        if (isInlineComponentObj(val)) {
          const childRes = flattenNode(val, depth + 1);

          if (!childRes.ok) {
            return childRes;
          }

          node[key] = childRes.id;
        } else {
          node[key] = val;
        }

        continue;
      }

      if (key === "children") {
        if (Array.isArray(val)) {
          const childIds: string[] = [];

          for (const item of val) {
            if (isInlineComponentObj(item)) {
              const childRes = flattenNode(item, depth + 1);

              if (!childRes.ok) {
                return childRes;
              }

              childIds.push(childRes.id);
            } else if (isString(item)) {
              childIds.push(item);
            } else {
              return {
                ok: false,
                reason: "A2UI children entry must be string ID or component object",
              };
            }
          }

          if (compName === "Card") {
            if (childIds.length === 1 && childIds[0]) {
              node.child = childIds[0];
            } else if (childIds.length > 1) {
              if (flat.length >= MAX_COMPONENTS_PER_SURFACE) {
                return { ok: false, reason: "A2UI surface exceeds maximum component count" };
              }

              const colId = allocSemanticId("Column");
              flat.push({ id: colId, component: "Column", children: childIds });
              node.child = colId;
            }
          } else {
            node.children = childIds;
          }
        } else if (isDataRecord(val)) {
          // Preserve A2UI v1.0 template object `{ componentId, path }`.
          node.children = { ...val };
        } else {
          node.children = val;
        }

        continue;
      }

      if ((key === "tabItems" || key === "tabs") && Array.isArray(val)) {
        const nextItems: DataValue[] = [];

        for (const item of val) {
          if (isDataRecord(item) && isInlineComponentObj(item.child)) {
            const childRes = flattenNode(item.child, depth + 1);

            if (!childRes.ok) {
              return childRes;
            }

            nextItems.push({ ...item, child: childRes.id });
          } else {
            nextItems.push(item);
          }
        }

        node[key] = nextItems;
        continue;
      }

      // Preserve business fields (`messageId`, `actionContext`, etc.) untouched.
      node[key] = val;
    }

    node.id = nodeId;
    flat[slotIdx] = node;

    return { ok: true, id: nodeId };
  };

  for (const rawComp of components) {
    if (!isDataRecord(rawComp)) {
      return { ok: false, reason: "invalid component node" };
    }

    const res = flattenNode(rawComp, 0);

    if (!res.ok) {
      return res;
    }
  }

  const remapRef = (rawRef: string): string =>
    idMap.get(rawRef.trim()) ?? normalizeRawComponentId(rawRef);

  for (const comp of flat) {
    for (const refKey of ["child", "trigger", "content"] as const) {
      const refVal = comp[refKey];

      if (isString(refVal)) {
        comp[refKey] = remapRef(refVal);
      }
    }

    if (Array.isArray(comp.children)) {
      comp.children = comp.children.map((entry) => (isString(entry) ? remapRef(entry) : entry));
    } else if (isDataRecord(comp.children) && isString(comp.children.componentId)) {
      comp.children = {
        ...comp.children,
        componentId: remapRef(comp.children.componentId),
      };
    }

    if (Array.isArray(comp.tabItems)) {
      comp.tabItems = comp.tabItems.map((item) => {
        if (isDataRecord(item) && isString(item.child)) {
          return { ...item, child: remapRef(item.child) };
        }

        return item;
      });
    }

    if (Array.isArray(comp.tabs)) {
      comp.tabs = comp.tabs.map((item) => {
        if (isDataRecord(item) && isString(item.child)) {
          return { ...item, child: remapRef(item.child) };
        }

        return item;
      });
    }

    if (!isString(comp.id) || !isValidUax31AsciiId(comp.id)) {
      return {
        ok: false,
        reason: `invalid A2UI component id: ${isString(comp.id) ? comp.id : "non-string"}`,
      };
    }
  }

  return { ok: true, components: flat };
}

export function normalizeAndValidateA2uiSurfaceMessages(
  messages: readonly DataRecord[],
): { valid: true; messages: DataRecord[] } | { valid: false; reason: string } {
  if (messages.length === 0) {
    return { valid: false, reason: "empty A2UI surface" };
  }

  let hasCreate = false;
  const normalized: DataRecord[] = [];

  for (const msg of messages) {
    if (msg.version !== A2UI_PROTOCOL_VERSION) {
      return { valid: false, reason: 'A2UI message version must be "1.0"' };
    }

    const create = msg.createSurface;
    const update = msg.updateComponents;
    const updateModel = msg.updateDataModel;
    const deleteSurface = msg.deleteSurface;

    if (
      !isDataRecord(create) &&
      !isDataRecord(update) &&
      !isDataRecord(updateModel) &&
      !isDataRecord(deleteSurface)
    ) {
      return { valid: false, reason: "unknown A2UI v1.0 message kind" };
    }

    if (isDataRecord(create)) {
      if (!isString(create.surfaceId) || create.surfaceId.trim().length === 0) {
        return { valid: false, reason: "createSurface requires non-empty surfaceId" };
      }

      hasCreate = true;
    }

    if (isDataRecord(update)) {
      const comps = update.components;

      if (!Array.isArray(comps)) {
        return { valid: false, reason: "updateComponents requires components array" };
      }

      const normRes = normalizeUpdateComponents(comps);

      if (!normRes.ok) {
        return { valid: false, reason: normRes.reason };
      }

      normalized.push({
        ...msg,
        updateComponents: {
          ...update,
          components: normRes.components,
        },
      });
      continue;
    }

    normalized.push(msg);
  }

  if (!hasCreate) {
    return { valid: false, reason: "A2UI surface payload missing createSurface" };
  }

  return { valid: true, messages: normalized };
}

export function validateA2uiSurfaceMessages(
  messages: readonly DataRecord[],
): { valid: true } | { valid: false; reason: string } {
  const res = normalizeAndValidateA2uiSurfaceMessages(messages);

  return res.valid ? { valid: true } : res;
}
