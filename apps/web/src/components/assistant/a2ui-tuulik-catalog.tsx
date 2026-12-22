import * as React from "react";
import { createComponentImplementation, type ReactCatalogComponent } from "@a2ui/react";
import { Catalog, type ComponentApi } from "@a2ui/web_core";
import { basicCatalog } from "@a2ui/web_core/catalogs/basic/v1";
import { AlertTriangleIcon, MailIcon, SparklesIcon } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { isDataRecord, isString, type DataRecord } from "@/lib/utils";
import { OtpEchoChip } from "./otp-echo-chip";

export const TUULIK_A2UI_CATALOG_ID = "https://tuulik.app/a2ui/v1/catalog.json";

export interface AssistantComposeDraftPrefill {
  to?: string[];
  subject?: string;
  bodyText?: string;
}

export interface A2uiTuulikHostContextValue {
  maskOtpInDisplay: boolean;
  categories: readonly { id: string; name: string }[];
  busy: boolean;
  executedAction: string | null;
  dispatchHostAction: (actionName: string, context: DataRecord) => Promise<void>;
}

const DEFAULT_HOST_CONTEXT: A2uiTuulikHostContextValue = {
  maskOtpInDisplay: false,
  categories: [],
  busy: false,
  executedAction: null,
  dispatchHostAction: async () => {},
};

export const A2uiTuulikHostContext =
  React.createContext<A2uiTuulikHostContextValue>(DEFAULT_HOST_CONTEXT);

function useTuulikA2uiHost(): A2uiTuulikHostContextValue {
  return React.useContext(A2uiTuulikHostContext);
}

function readStringProp(props: DataRecord, key: string): string {
  const val = props[key];

  return isString(val) ? val : "";
}

function readOptionalStringProp(props: DataRecord, key: string): string | undefined {
  const val = readStringProp(props, key).trim();

  return val.length > 0 ? val : undefined;
}

function readRecordProp(props: DataRecord, key: string): DataRecord {
  const val = props[key];

  return isDataRecord(val) ? val : {};
}

type BadgeTone = "default" | "secondary" | "warning" | "destructive" | "success";

function resolveBadgeTone(raw: string | undefined): BadgeTone {
  switch (raw) {
    case "default":
    case "secondary":
    case "warning":
    case "destructive":
    case "success":
      return raw;
    default:
      return "secondary";
  }
}

function badgeToneClassName(tone: BadgeTone): string {
  switch (tone) {
    case "warning":
      return "border-amber-500/35 bg-amber-500/10 text-amber-700 dark:text-amber-300";
    case "success":
      return "border-emerald-500/35 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300";
    case "destructive":
      return "border-destructive/35 bg-destructive/10 text-destructive";
    default:
      return "";
  }
}

const TUULIK_CATALOG_SCHEMA_DOC = {
  catalogId: TUULIK_A2UI_CATALOG_ID,
  components: {
    Badge: {
      type: "object",
      properties: {
        component: { const: "Badge" },
        label: { $ref: "common_types.json#/$defs/DynamicString" },
        tone: { $ref: "common_types.json#/$defs/DynamicString" },
      },
      required: ["component", "label"],
    },
    StatusBadge: {
      type: "object",
      properties: {
        component: { const: "StatusBadge" },
        label: { $ref: "common_types.json#/$defs/DynamicString" },
        tone: { $ref: "common_types.json#/$defs/DynamicString" },
      },
      required: ["component", "label"],
    },
    EmailCard: {
      type: "object",
      properties: {
        component: { const: "EmailCard" },
        messageId: { $ref: "common_types.json#/$defs/DynamicString" },
        subject: { $ref: "common_types.json#/$defs/DynamicString" },
        sender: { $ref: "common_types.json#/$defs/DynamicString" },
        snippet: { $ref: "common_types.json#/$defs/DynamicString" },
        receivedAt: { $ref: "common_types.json#/$defs/DynamicString" },
        category: { $ref: "common_types.json#/$defs/DynamicString" },
        urgency: { $ref: "common_types.json#/$defs/DynamicString" },
      },
      required: ["component", "messageId", "subject"],
    },
    ActionConfirm: {
      type: "object",
      properties: {
        component: { const: "ActionConfirm" },
        title: { $ref: "common_types.json#/$defs/DynamicString" },
        description: { $ref: "common_types.json#/$defs/DynamicString" },
        confirmLabel: { $ref: "common_types.json#/$defs/DynamicString" },
        tone: { $ref: "common_types.json#/$defs/DynamicString" },
        actionName: { $ref: "common_types.json#/$defs/DynamicString" },
        actionContext: { type: "object", additionalProperties: true },
      },
      required: ["component", "title", "actionName"],
    },
    RuleForm: {
      type: "object",
      properties: {
        component: { const: "RuleForm" },
        title: { $ref: "common_types.json#/$defs/DynamicString" },
        matchType: { $ref: "common_types.json#/$defs/DynamicString" },
        matchValue: { $ref: "common_types.json#/$defs/DynamicString" },
        targetCategoryId: { $ref: "common_types.json#/$defs/DynamicString" },
        urgency: { $ref: "common_types.json#/$defs/DynamicString" },
        confirmLabel: { $ref: "common_types.json#/$defs/DynamicString" },
      },
      required: ["component"],
    },
    OtpChip: {
      type: "object",
      properties: {
        component: { const: "OtpChip" },
        messageId: { $ref: "common_types.json#/$defs/DynamicString" },
        label: { $ref: "common_types.json#/$defs/DynamicString" },
      },
      required: ["component", "messageId"],
    },
  },
};

function requireSchemaComponent(
  catalog: ReturnType<typeof Catalog.fromJson>,
  name: string,
): ComponentApi {
  const api = catalog.components.get(name);

  if (!api) {
    throw new Error(`Missing Tuulik A2UI component schema: ${name}`);
  }

  return api;
}

function TuulikBadgeView({ props }: { props: DataRecord }) {
  const label = readStringProp(props, "label");
  const tone = resolveBadgeTone(readOptionalStringProp(props, "tone"));

  const variant =
    tone === "destructive" ? "destructive" : tone === "default" ? "default" : "secondary";

  return (
    <Badge
      variant={variant}
      data-testid="a2ui-badge"
      className={`text-[11px] font-medium ${badgeToneClassName(tone)}`}
    >
      {label}
    </Badge>
  );
}

function TuulikEmailCardView({ props }: { props: DataRecord }) {
  const { dispatchHostAction } = useTuulikA2uiHost();
  const messageId = readStringProp(props, "messageId");
  const subject = readStringProp(props, "subject") || "（无主题）";
  const sender = readOptionalStringProp(props, "sender");
  const snippet = readOptionalStringProp(props, "snippet");
  const receivedAt = readOptionalStringProp(props, "receivedAt");
  const category = readOptionalStringProp(props, "category");
  const urgency = readOptionalStringProp(props, "urgency");

  return (
    <button
      type="button"
      data-testid="a2ui-email-card"
      onClick={() => {
        if (messageId) {
          void dispatchHostAction("open_message", { messageId });
        }
      }}
      className="flex w-full min-w-0 flex-col gap-1 rounded-lg border border-border/80 bg-background px-2.5 py-2 text-left transition-colors hover:border-primary/40 hover:bg-accent/50"
    >
      <div className="flex min-w-0 items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <MailIcon className="size-3.5 shrink-0 text-primary" aria-hidden="true" />
          <span className="truncate text-xs font-medium text-foreground">{subject}</span>
        </div>
        {receivedAt && (
          <span className="shrink-0 text-[10px] tabular-nums text-muted-foreground">
            {receivedAt}
          </span>
        )}
      </div>
      {sender && <p className="truncate text-[11px] text-muted-foreground">{sender}</p>}
      {snippet && (
        <p className="line-clamp-2 text-[11px] leading-snug text-muted-foreground/90">{snippet}</p>
      )}
      {(category || urgency) && (
        <div className="mt-0.5 flex flex-wrap items-center gap-1">
          {urgency && (
            <Badge
              variant="secondary"
              className={`h-4 px-1.5 text-[10px] ${
                urgency === "instant"
                  ? badgeToneClassName("warning")
                  : urgency === "silent"
                    ? ""
                    : badgeToneClassName("success")
              }`}
            >
              {urgency}
            </Badge>
          )}
          {category && (
            <Badge variant="outline" className="h-4 px-1.5 text-[10px] text-muted-foreground">
              {category}
            </Badge>
          )}
        </div>
      )}
    </button>
  );
}

function TuulikActionConfirmView({ props }: { props: DataRecord }) {
  const { busy, executedAction, dispatchHostAction } = useTuulikA2uiHost();
  const title = readStringProp(props, "title");
  const description = readOptionalStringProp(props, "description");
  const confirmLabel = readOptionalStringProp(props, "confirmLabel") ?? "确认执行";
  const tone = resolveBadgeTone(readOptionalStringProp(props, "tone"));
  const actionName = readStringProp(props, "actionName");
  const actionContext = readRecordProp(props, "actionContext");
  const isAlreadyExecuted = executedAction !== null;

  const containerClass =
    tone === "destructive"
      ? "border-destructive/40 bg-destructive/5"
      : tone === "warning"
        ? "border-amber-500/40 bg-amber-500/5"
        : "border-border/80 bg-muted/30";

  return (
    <div
      data-testid="a2ui-action-confirm"
      className={`flex flex-col gap-2 rounded-lg border px-2.5 py-2 ${containerClass}`}
    >
      <div className="flex items-start gap-2">
        {tone === "destructive" || tone === "warning" ? (
          <AlertTriangleIcon
            className={`mt-0.5 size-3.5 shrink-0 ${
              tone === "destructive" ? "text-destructive" : "text-amber-600 dark:text-amber-400"
            }`}
            aria-hidden="true"
          />
        ) : (
          <SparklesIcon className="mt-0.5 size-3.5 shrink-0 text-primary" aria-hidden="true" />
        )}
        <div className="min-w-0 flex-1 space-y-0.5">
          <p className="text-xs font-medium text-foreground">{title}</p>
          {description && (
            <p className="text-[11px] leading-snug text-muted-foreground">{description}</p>
          )}
        </div>
      </div>
      <div className="flex justify-end">
        <Button
          type="button"
          size="xs"
          variant={tone === "destructive" ? "destructive" : "default"}
          disabled={busy || isAlreadyExecuted || !actionName}
          onClick={() => {
            if (actionName) {
              void dispatchHostAction(actionName, actionContext);
            }
          }}
        >
          {confirmLabel}
        </Button>
      </div>
    </div>
  );
}

function TuulikRuleFormView({ props }: { props: DataRecord }) {
  const { categories, busy, executedAction, dispatchHostAction } = useTuulikA2uiHost();
  const title = readOptionalStringProp(props, "title") ?? "分类规则建议";
  const initialMatchType = readOptionalStringProp(props, "matchType") ?? "domain";
  const initialMatchValue = readOptionalStringProp(props, "matchValue") ?? "";

  const initialCategoryId =
    readOptionalStringProp(props, "targetCategoryId") ?? categories[0]?.id ?? "work";

  const initialUrgency = readOptionalStringProp(props, "urgency") ?? "digest";
  const confirmLabel = readOptionalStringProp(props, "confirmLabel") ?? "应用规则";

  const [matchType, setMatchType] = React.useState(initialMatchType);
  const [matchValue, setMatchValue] = React.useState(initialMatchValue);
  const [targetCategoryId, setTargetCategoryId] = React.useState(initialCategoryId);
  const [urgency, setUrgency] = React.useState(initialUrgency);

  const disabled = busy || executedAction !== null;

  return (
    <form
      data-testid="a2ui-rule-form"
      className="flex flex-col gap-2 rounded-lg border border-border/80 bg-muted/25 px-2.5 py-2"
      onSubmit={(e) => {
        e.preventDefault();

        if (!matchValue.trim() || !targetCategoryId.trim() || disabled) {
          return;
        }

        void dispatchHostAction("rule_apply", {
          matchType,
          matchValue: matchValue.trim(),
          targetCategoryId: targetCategoryId.trim(),
          urgency,
        });
      }}
    >
      <p className="text-xs font-medium text-foreground">{title}</p>
      <div className="grid grid-cols-[96px_1fr] gap-1.5">
        <select
          aria-label="匹配类型"
          value={matchType}
          disabled={disabled}
          onChange={(e) => setMatchType(e.currentTarget.value)}
          className="h-7 rounded-md border border-input bg-background px-1.5 text-[11px] text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/40"
        >
          <option value="sender">发件人</option>
          <option value="domain">域名</option>
          <option value="subject_keyword">主题关键词</option>
        </select>
        <Input
          aria-label="匹配值"
          value={matchValue}
          disabled={disabled}
          onChange={(e) => setMatchValue(e.currentTarget.value)}
          placeholder="例如 github.com"
          className="h-7 text-[11px]"
        />
      </div>
      <div className="grid grid-cols-2 gap-1.5">
        {categories.length > 0 ? (
          <select
            aria-label="目标分类"
            value={targetCategoryId}
            disabled={disabled}
            onChange={(e) => setTargetCategoryId(e.currentTarget.value)}
            className="h-7 rounded-md border border-input bg-background px-1.5 text-[11px] text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/40"
          >
            {!categories.some((c) => c.id === targetCategoryId) && targetCategoryId && (
              <option value={targetCategoryId}>{targetCategoryId}</option>
            )}
            {categories.map((cat) => (
              <option key={cat.id} value={cat.id}>
                {cat.name}
              </option>
            ))}
          </select>
        ) : (
          <Input
            aria-label="目标分类"
            value={targetCategoryId}
            disabled={disabled}
            onChange={(e) => setTargetCategoryId(e.currentTarget.value)}
            placeholder="分类 ID"
            className="h-7 text-[11px]"
          />
        )}
        <select
          aria-label="紧急度"
          value={urgency}
          disabled={disabled}
          onChange={(e) => setUrgency(e.currentTarget.value)}
          className="h-7 rounded-md border border-input bg-background px-1.5 text-[11px] text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/40"
        >
          <option value="instant">即时提醒</option>
          <option value="digest">定时汇总</option>
          <option value="silent">静默归档</option>
        </select>
      </div>
      <div className="flex justify-end">
        <Button type="submit" size="xs" disabled={disabled || !matchValue.trim()}>
          {confirmLabel}
        </Button>
      </div>
    </form>
  );
}

function TuulikOtpChipView({ props }: { props: DataRecord }) {
  const { maskOtpInDisplay } = useTuulikA2uiHost();
  const messageId = readStringProp(props, "messageId");
  const label = readOptionalStringProp(props, "label");

  if (!messageId) {
    return null;
  }

  return (
    <div
      data-testid="a2ui-otp-chip"
      className="flex flex-wrap items-center gap-2 rounded-lg border border-border/70 bg-muted/25 px-2.5 py-1.5"
    >
      {label && <span className="text-[11px] text-muted-foreground">{label}</span>}
      <OtpEchoChip messageId={messageId} maskOtpInDisplay={maskOtpInDisplay} />
    </div>
  );
}

let cachedCatalogs: Catalog<ReactCatalogComponent>[] | null = null;

export function getTuulikA2uiCatalogs(): Catalog<ReactCatalogComponent>[] {
  if (cachedCatalogs) {
    return cachedCatalogs;
  }

  const schemaCatalog = Catalog.fromJson(TUULIK_CATALOG_SCHEMA_DOC, "1.0");

  const customImpls: ReactCatalogComponent[] = [
    createComponentImplementation(requireSchemaComponent(schemaCatalog, "Badge"), ({ props }) => (
      <TuulikBadgeView props={isDataRecord(props) ? props : {}} />
    )),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "StatusBadge"),
      ({ props }) => <TuulikBadgeView props={isDataRecord(props) ? props : {}} />,
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "EmailCard"),
      ({ props }) => <TuulikEmailCardView props={isDataRecord(props) ? props : {}} />,
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "ActionConfirm"),
      ({ props }) => <TuulikActionConfirmView props={isDataRecord(props) ? props : {}} />,
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "RuleForm"),
      ({ props }) => <TuulikRuleFormView props={isDataRecord(props) ? props : {}} />,
    ),
    createComponentImplementation(requireSchemaComponent(schemaCatalog, "OtpChip"), ({ props }) => (
      <TuulikOtpChipView props={isDataRecord(props) ? props : {}} />
    )),
  ];

  // SAFETY: basicCatalog contains WebComponentImplementation entries compatible with ReactCatalogComponent.
  const basicComponents = Array.from(basicCatalog.components.values()) as ReactCatalogComponent[];

  // SAFETY: copyWith preserves basicCatalog's component map shape and adds typed ReactCatalogComponent implementations.
  const extendedBasic = basicCatalog.copyWith({
    components: [...basicComponents, ...customImpls],
  }) as Catalog<ReactCatalogComponent>;

  // SAFETY: derive preserves basicCatalog entries under TUULIK_A2UI_CATALOG_ID with ReactCatalogComponent implementations.
  const tuulikCatalog = basicCatalog.derive({
    catalogId: TUULIK_A2UI_CATALOG_ID,
    components: [...Array.from(basicCatalog.components.keys()), ...customImpls],
  }) as Catalog<ReactCatalogComponent>;

  cachedCatalogs = [extendedBasic, tuulikCatalog];

  return cachedCatalogs;
}
