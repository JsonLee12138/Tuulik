import * as React from "react";
import { createComponentImplementation, type ReactCatalogComponent } from "@a2ui/react";
import { Catalog, type ComponentApi } from "@a2ui/web_core";
import { basicCatalog } from "@a2ui/web_core/catalogs/basic/v1";
import { AlertTriangleIcon, MailIcon, SparklesIcon } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ActionConfirmPreview } from "@/components/workbench/action-confirm-preview";
import { isDataRecord, isFunction, isString, type DataRecord } from "@/lib/utils";
import type { AccountSummary } from "@/services/transport";
import {
  A2uiCardView,
  A2uiCheckBoxView,
  A2uiChoicePickerView,
  A2uiColumnView,
  A2uiDateTimeInputView,
  A2uiDividerView,
  A2uiIconView,
  A2uiListView,
  A2uiModalView,
  A2uiRowView,
  A2uiSliderView,
  A2uiTabsView,
  A2uiTextFieldView,
} from "./a2ui-basic-views";
import { AssistantMarkdown } from "./assistant-markdown";
import { OtpEchoChip } from "./otp-echo-chip";

export const TUULIK_A2UI_CATALOG_ID = "https://tuulik.app/a2ui/v1/catalog.json";

const REPEATABLE_A2UI_ACTIONS = new Set(["open_message", "open_compose_draft", "open_settings"]);

function isOneShotA2uiAction(actionName: string): boolean {
  const trimmed = actionName.trim();

  return trimmed.length > 0 && !REPEATABLE_A2UI_ACTIONS.has(trimmed);
}

export interface AssistantComposeDraftPrefill {
  to?: string[];
  subject?: string;
  bodyText?: string;
}

export interface A2uiTuulikHostContextValue {
  maskOtpInDisplay: boolean;
  categories: readonly { id: string; name: string }[];
  accounts: readonly Pick<AccountSummary, "id" | "email" | "providerId">[];
  busy: boolean;
  executedAction: string | null;
  dispatchHostAction: (
    actionName: string,
    context: DataRecord,
    options?: { confirmedInUi?: boolean },
  ) => Promise<void>;
}

const DEFAULT_HOST_CONTEXT: A2uiTuulikHostContextValue = {
  maskOtpInDisplay: false,
  categories: [],
  accounts: [],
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

const DYN_ANY = { $ref: "common_types.json#/$defs/DynamicValue" };
const CHILD_REF = { $ref: "common_types.json#/$defs/Child" };
const CHILD_LIST_REF = { $ref: "common_types.json#/$defs/ChildList" };

const TUULIK_CATALOG_SCHEMA_DOC = {
  catalogId: TUULIK_A2UI_CATALOG_ID,
  components: {
    Row: {
      type: "object",
      properties: {
        component: { const: "Row" },
        children: CHILD_LIST_REF,
        justify: DYN_ANY,
        align: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    Column: {
      type: "object",
      properties: {
        component: { const: "Column" },
        children: CHILD_LIST_REF,
        justify: DYN_ANY,
        align: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    List: {
      type: "object",
      properties: {
        component: { const: "List" },
        children: CHILD_LIST_REF,
        direction: DYN_ANY,
        align: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    Card: {
      type: "object",
      properties: { component: { const: "Card" }, child: CHILD_REF, children: CHILD_LIST_REF },
      required: ["component"],
      additionalProperties: true,
    },
    Divider: {
      type: "object",
      properties: { component: { const: "Divider" }, axis: DYN_ANY, orientation: DYN_ANY },
      required: ["component"],
      additionalProperties: true,
    },
    Icon: {
      type: "object",
      properties: { component: { const: "Icon" }, name: DYN_ANY, icon: DYN_ANY },
      required: ["component"],
      additionalProperties: true,
    },
    CheckBox: {
      type: "object",
      properties: {
        component: { const: "CheckBox" },
        label: DYN_ANY,
        text: DYN_ANY,
        title: DYN_ANY,
        value: DYN_ANY,
        checked: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    TextField: {
      type: "object",
      properties: {
        component: { const: "TextField" },
        label: DYN_ANY,
        title: DYN_ANY,
        value: DYN_ANY,
        defaultValue: DYN_ANY,
        placeholder: DYN_ANY,
        variant: DYN_ANY,
        multiline: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    ChoicePicker: {
      type: "object",
      properties: {
        component: { const: "ChoicePicker" },
        label: DYN_ANY,
        title: DYN_ANY,
        options: DYN_ANY,
        choices: DYN_ANY,
        items: DYN_ANY,
        value: DYN_ANY,
        selected: DYN_ANY,
        variant: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    Tabs: {
      type: "object",
      properties: {
        component: { const: "Tabs" },
        tabs: {
          type: "array",
          items: {
            type: "object",
            properties: {
              title: DYN_ANY,
              label: DYN_ANY,
              child: CHILD_REF,
              content: CHILD_REF,
            },
            additionalProperties: true,
          },
        },
        tabItems: {
          type: "array",
          items: {
            type: "object",
            properties: {
              title: DYN_ANY,
              label: DYN_ANY,
              child: CHILD_REF,
              content: CHILD_REF,
            },
            additionalProperties: true,
          },
        },
      },
      required: ["component"],
      additionalProperties: true,
    },
    DateTimeInput: {
      type: "object",
      properties: {
        component: { const: "DateTimeInput" },
        label: DYN_ANY,
        value: DYN_ANY,
        enableDate: DYN_ANY,
        enableTime: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    Slider: {
      type: "object",
      properties: {
        component: { const: "Slider" },
        label: DYN_ANY,
        min: DYN_ANY,
        max: DYN_ANY,
        steps: DYN_ANY,
        value: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    Modal: {
      type: "object",
      properties: {
        component: { const: "Modal" },
        trigger: CHILD_REF,
        content: CHILD_REF,
      },
      required: ["component"],
      additionalProperties: true,
    },
    Text: {
      type: "object",
      properties: {
        component: { const: "Text" },
        text: DYN_ANY,
        content: DYN_ANY,
        label: DYN_ANY,
        variant: DYN_ANY,
        weight: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    Button: {
      type: "object",
      properties: {
        component: { const: "Button" },
        child: CHILD_REF,
        label: DYN_ANY,
        text: DYN_ANY,
        title: DYN_ANY,
        variant: DYN_ANY,
        action: {},
        actionName: DYN_ANY,
        actionContext: { type: "object", additionalProperties: true },
        weight: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    Badge: {
      type: "object",
      properties: {
        component: { const: "Badge" },
        label: DYN_ANY,
        text: DYN_ANY,
        title: DYN_ANY,
        tone: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    StatusBadge: {
      type: "object",
      properties: {
        component: { const: "StatusBadge" },
        label: DYN_ANY,
        text: DYN_ANY,
        title: DYN_ANY,
        tone: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    EmailCard: {
      type: "object",
      properties: {
        component: { const: "EmailCard" },
        messageId: DYN_ANY,
        subject: DYN_ANY,
        sender: DYN_ANY,
        snippet: DYN_ANY,
        receivedAt: DYN_ANY,
        category: DYN_ANY,
        urgency: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    ActionConfirm: {
      type: "object",
      properties: {
        component: { const: "ActionConfirm" },
        title: DYN_ANY,
        label: DYN_ANY,
        description: DYN_ANY,
        confirmLabel: DYN_ANY,
        tone: DYN_ANY,
        actionName: DYN_ANY,
        action: DYN_ANY,
        actionContext: { type: "object", additionalProperties: true },
      },
      required: ["component"],
      additionalProperties: true,
    },
    RuleForm: {
      type: "object",
      properties: {
        component: { const: "RuleForm" },
        title: DYN_ANY,
        matchType: DYN_ANY,
        matchValue: DYN_ANY,
        targetCategoryId: DYN_ANY,
        urgency: DYN_ANY,
        confirmLabel: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
    },
    OtpChip: {
      type: "object",
      properties: {
        component: { const: "OtpChip" },
        messageId: DYN_ANY,
        label: DYN_ANY,
      },
      required: ["component"],
      additionalProperties: true,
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
  const label =
    readStringProp(props, "label") ||
    readStringProp(props, "text") ||
    readStringProp(props, "title");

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

function formatUrgencyLabel(raw: string): string {
  switch (raw.trim()) {
    case "instant":
      return "即时提醒";
    case "digest":
      return "定时汇总";
    case "silent":
      return "静默归档";
    default:
      return raw;
  }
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
              {formatUrgencyLabel(urgency)}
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
  const { accounts, busy, executedAction, dispatchHostAction } = useTuulikA2uiHost();
  const title = readStringProp(props, "title") || readStringProp(props, "label");
  const description = readOptionalStringProp(props, "description");
  const confirmLabel = readOptionalStringProp(props, "confirmLabel") ?? "确认执行";
  const tone = resolveBadgeTone(readOptionalStringProp(props, "tone"));
  const actionName = readStringProp(props, "actionName") || readStringProp(props, "action");
  const actionContext = readRecordProp(props, "actionContext");
  const isAlreadyExecuted = executedAction !== null;

  const isSendEmail =
    actionName === "send_email" || actionName === "send_mail" || actionName === "sendEmail";

  const initialAccountId =
    readOptionalStringProp(actionContext, "accountId") ??
    readOptionalStringProp(actionContext, "from") ??
    "";

  const [selectedAccountId, setSelectedAccountId] = React.useState<string>("");

  const resolvedAccountId =
    selectedAccountId ||
    accounts.find(
      (acc) =>
        acc.id === initialAccountId || acc.email.toLowerCase() === initialAccountId.toLowerCase(),
    )?.id ||
    accounts[0]?.id ||
    "";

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
      <ActionConfirmPreview
        actionKind={actionName}
        payload={actionContext}
        accounts={isSendEmail ? accounts : []}
        selectedAccountId={isSendEmail ? resolvedAccountId : undefined}
        onSelectAccountId={isSendEmail ? setSelectedAccountId : undefined}
        disabled={busy || isAlreadyExecuted}
      />
      {!isAlreadyExecuted && (
        <div className="flex justify-end">
          <Button
            type="button"
            size="xs"
            variant={tone === "destructive" ? "destructive" : "default"}
            disabled={busy || !actionName}
            onClick={() => {
              if (actionName) {
                const mergedContext: DataRecord =
                  isSendEmail && resolvedAccountId
                    ? { ...actionContext, accountId: resolvedAccountId }
                    : actionContext;

                void dispatchHostAction(actionName, mergedContext, { confirmedInUi: true });
              }
            }}
          >
            {confirmLabel}
          </Button>
        </div>
      )}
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

        void dispatchHostAction(
          "rule_apply",
          {
            matchType,
            matchValue: matchValue.trim(),
            targetCategoryId: targetCategoryId.trim(),
            urgency,
          },
          { confirmedInUi: true },
        );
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
      {executedAction === null && (
        <div className="flex justify-end">
          <Button type="submit" size="xs" disabled={disabled || !matchValue.trim()}>
            {confirmLabel}
          </Button>
        </div>
      )}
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

function TuulikTextView({ props }: { props: DataRecord }) {
  const { maskOtpInDisplay } = useTuulikA2uiHost();

  const text =
    readStringProp(props, "text") ||
    readStringProp(props, "content") ||
    readStringProp(props, "label");

  const variant = readOptionalStringProp(props, "variant")?.toLowerCase() ?? "body";

  if (!text) {
    return null;
  }

  switch (variant) {
    case "h1":
      return <h1 className="text-sm font-semibold leading-snug text-foreground">{text}</h1>;
    case "h2":
      return <h2 className="text-[13px] font-semibold leading-snug text-foreground">{text}</h2>;
    case "h3":
    case "title":
    case "heading":
      return <h3 className="text-xs font-semibold leading-snug text-foreground">{text}</h3>;
    case "h4":
    case "subtitle":
      return <h4 className="text-xs font-medium leading-snug text-foreground">{text}</h4>;
    case "h5":
      return <h5 className="text-xs font-medium leading-snug text-foreground">{text}</h5>;
    case "h6":
      return <h6 className="text-[11px] font-medium leading-snug text-muted-foreground">{text}</h6>;
    case "caption":
    case "muted":
      return <p className="text-[11px] leading-snug text-muted-foreground">{text}</p>;
    default:
      return <AssistantMarkdown content={text} maskOtpInDisplay={maskOtpInDisplay} />;
  }
}

function resolveButtonVariant(
  raw: string | undefined,
): "default" | "outline" | "secondary" | "ghost" | "destructive" {
  switch (raw?.toLowerCase()) {
    case "primary":
      return "default";
    case "borderless":
    case "ghost":
    case "link":
      return "ghost";
    case "destructive":
    case "danger":
      return "destructive";
    case "secondary":
      return "secondary";
    default:
      return "outline";
  }
}

function resolveButtonAction(props: DataRecord): { name: string; context: DataRecord } | null {
  const rawAction = props.action;
  const fallbackContext = readRecordProp(props, "actionContext");

  if (isDataRecord(rawAction)) {
    const evt = rawAction.event;

    if (isDataRecord(evt) && isString(evt.name) && evt.name.trim().length > 0) {
      return {
        name: evt.name.trim(),
        context: isDataRecord(evt.context) ? evt.context : fallbackContext,
      };
    }

    if (isString(rawAction.name) && rawAction.name.trim().length > 0) {
      return {
        name: rawAction.name.trim(),
        context: isDataRecord(rawAction.context) ? rawAction.context : fallbackContext,
      };
    }
  } else if (isString(rawAction) && rawAction.trim().length > 0) {
    return {
      name: rawAction.trim(),
      context: fallbackContext,
    };
  }

  const actionName = readOptionalStringProp(props, "actionName");

  if (actionName) {
    return { name: actionName, context: fallbackContext };
  }

  return null;
}

function TuulikButtonView({
  props,
  buildChild,
}: {
  props: DataRecord;
  buildChild: (id: string, basePath?: string) => React.ReactNode;
}) {
  const { busy, executedAction, dispatchHostAction } = useTuulikA2uiHost();
  const childId = readOptionalStringProp(props, "child");

  const explicitLabel =
    readStringProp(props, "label") ||
    readStringProp(props, "text") ||
    readStringProp(props, "title");

  const variant = resolveButtonVariant(readOptionalStringProp(props, "variant"));
  const resolvedAction = resolveButtonAction(props);
  const actionFn = isFunction(props.action) ? props.action : null;

  const isOneShot = resolvedAction ? isOneShotA2uiAction(resolvedAction.name) : actionFn !== null;

  if (isOneShot && executedAction !== null) {
    return null;
  }

  return (
    <Button
      type="button"
      size="xs"
      variant={variant}
      disabled={busy}
      onClick={() => {
        if (actionFn) {
          actionFn();

          return;
        }

        if (resolvedAction) {
          void dispatchHostAction(resolvedAction.name, resolvedAction.context);
        }
      }}
    >
      {childId ? buildChild(childId) : explicitLabel}
    </Button>
  );
}

let cachedCatalogs: Catalog<ReactCatalogComponent>[] | null = null;

export function getTuulikA2uiCatalogs(): Catalog<ReactCatalogComponent>[] {
  if (cachedCatalogs) {
    return cachedCatalogs;
  }

  const schemaCatalog = Catalog.fromJson(TUULIK_CATALOG_SCHEMA_DOC, "1.0");

  const customImpls: ReactCatalogComponent[] = [
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "Row"),
      ({ props, buildChild }) => (
        <A2uiRowView props={isDataRecord(props) ? props : {}} buildChild={buildChild} />
      ),
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "Column"),
      ({ props, buildChild }) => (
        <A2uiColumnView props={isDataRecord(props) ? props : {}} buildChild={buildChild} />
      ),
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "List"),
      ({ props, buildChild }) => (
        <A2uiListView props={isDataRecord(props) ? props : {}} buildChild={buildChild} />
      ),
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "Card"),
      ({ props, buildChild }) => (
        <A2uiCardView props={isDataRecord(props) ? props : {}} buildChild={buildChild} />
      ),
    ),
    createComponentImplementation(requireSchemaComponent(schemaCatalog, "Divider"), ({ props }) => (
      <A2uiDividerView props={isDataRecord(props) ? props : {}} />
    )),
    createComponentImplementation(requireSchemaComponent(schemaCatalog, "Icon"), ({ props }) => (
      <A2uiIconView props={isDataRecord(props) ? props : {}} />
    )),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "CheckBox"),
      ({ props }) => <A2uiCheckBoxView props={isDataRecord(props) ? props : {}} />,
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "TextField"),
      ({ props }) => <A2uiTextFieldView props={isDataRecord(props) ? props : {}} />,
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "ChoicePicker"),
      ({ props }) => <A2uiChoicePickerView props={isDataRecord(props) ? props : {}} />,
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "Tabs"),
      ({ props, buildChild }) => (
        <A2uiTabsView props={isDataRecord(props) ? props : {}} buildChild={buildChild} />
      ),
    ),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "DateTimeInput"),
      ({ props }) => <A2uiDateTimeInputView props={isDataRecord(props) ? props : {}} />,
    ),
    createComponentImplementation(requireSchemaComponent(schemaCatalog, "Slider"), ({ props }) => (
      <A2uiSliderView props={isDataRecord(props) ? props : {}} />
    )),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "Modal"),
      ({ props, buildChild }) => (
        <A2uiModalView props={isDataRecord(props) ? props : {}} buildChild={buildChild} />
      ),
    ),
    createComponentImplementation(requireSchemaComponent(schemaCatalog, "Text"), ({ props }) => (
      <TuulikTextView props={isDataRecord(props) ? props : {}} />
    )),
    createComponentImplementation(
      requireSchemaComponent(schemaCatalog, "Button"),
      ({ props, buildChild }) => (
        <TuulikButtonView props={isDataRecord(props) ? props : {}} buildChild={buildChild} />
      ),
    ),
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

  // SAFETY: copyWith preserves basicCatalog's component map shape and registers only allowlisted components.
  const extendedBasic = basicCatalog.copyWith({
    components: customImpls,
  }) as Catalog<ReactCatalogComponent>;

  // SAFETY: derive preserves basicCatalog entries under TUULIK_A2UI_CATALOG_ID with only allowlisted components.
  const tuulikCatalog = basicCatalog.derive({
    catalogId: TUULIK_A2UI_CATALOG_ID,
    components: customImpls,
  }) as Catalog<ReactCatalogComponent>;

  cachedCatalogs = [extendedBasic, tuulikCatalog];

  return cachedCatalogs;
}
