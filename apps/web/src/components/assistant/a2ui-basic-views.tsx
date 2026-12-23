import * as React from "react";
import {
  AlertTriangleIcon,
  ArchiveIcon,
  CalendarIcon,
  CheckCircle2Icon,
  CheckIcon,
  ClockIcon,
  DownloadIcon,
  Edit3Icon,
  FileTextIcon,
  FilterIcon,
  FolderIcon,
  HelpCircleIcon,
  InboxIcon,
  InfoIcon,
  LockIcon,
  MailIcon,
  PlusIcon,
  RefreshCwIcon,
  SearchIcon,
  SendIcon,
  SettingsIcon,
  Share2Icon,
  SparklesIcon,
  StarIcon,
  TagIcon,
  Trash2Icon,
  XIcon,
} from "lucide-react";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogTrigger } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import {
  isBoolean,
  isDataRecord,
  isNumber,
  isString,
  type DataRecord,
  type DataValue,
} from "@/lib/utils";

type BuildChildFn = (id: string, basePath?: string) => React.ReactNode;

function readStr(props: DataRecord, keys: readonly string[]): string {
  for (const key of keys) {
    const val = props[key];

    if (isString(val)) {
      return val;
    }
  }

  return "";
}

function readNum(props: DataRecord, key: string, fallback: number): number {
  const val = props[key];

  return isNumber(val) ? val : fallback;
}

function mapJustifyClass(raw: string): string {
  switch (raw.toLowerCase()) {
    case "center":
      return "justify-center";
    case "end":
    case "flex-end":
      return "justify-end";
    case "spacebetween":
    case "space-between":
      return "justify-between";
    case "spacearound":
    case "space-around":
      return "justify-around";
    case "spaceevenly":
    case "space-evenly":
      return "justify-evenly";
    default:
      return "justify-start";
  }
}

function mapAlignClass(raw: string): string {
  switch (raw.toLowerCase()) {
    case "center":
      return "items-center";
    case "end":
    case "flex-end":
      return "items-end";
    case "start":
    case "flex-start":
      return "items-start";
    default:
      return "items-stretch";
  }
}

function renderChildList(children: DataValue, buildChild: BuildChildFn): React.ReactNode {
  if (!Array.isArray(children)) {
    return null;
  }

  return children.map((id, idx) =>
    isString(id) && id.trim().length > 0 ? (
      <React.Fragment key={`${id}-${idx}`}>{buildChild(id)}</React.Fragment>
    ) : null,
  );
}

export function A2uiRowView({
  props,
  buildChild,
}: {
  props: DataRecord;
  buildChild: BuildChildFn;
}) {
  const justify = mapJustifyClass(readStr(props, ["justify", "justifyContent"]));
  const align = mapAlignClass(readStr(props, ["align", "alignItems"]));

  return (
    <div className={`flex flex-row flex-wrap gap-2 ${justify} ${align}`}>
      {renderChildList(props.children, buildChild)}
    </div>
  );
}

export function A2uiColumnView({
  props,
  buildChild,
}: {
  props: DataRecord;
  buildChild: BuildChildFn;
}) {
  const justify = mapJustifyClass(readStr(props, ["justify", "justifyContent"]));
  const align = mapAlignClass(readStr(props, ["align", "alignItems"]));

  return (
    <div className={`flex flex-col gap-2 ${justify} ${align}`}>
      {renderChildList(props.children, buildChild)}
    </div>
  );
}

export function A2uiListView({
  props,
  buildChild,
}: {
  props: DataRecord;
  buildChild: BuildChildFn;
}) {
  const dir = readStr(props, ["direction"]).toLowerCase();
  const align = mapAlignClass(readStr(props, ["align", "alignItems"]));
  const layoutClass = dir === "horizontal" ? "flex-row flex-wrap" : "flex-col";

  return (
    <div className={`flex gap-1.5 ${layoutClass} ${align}`}>
      {renderChildList(props.children, buildChild)}
    </div>
  );
}

export function A2uiCardView({
  props,
  buildChild,
}: {
  props: DataRecord;
  buildChild: BuildChildFn;
}) {
  const childId = readStr(props, ["child"]);

  return (
    <div className="rounded-lg border border-border/75 bg-card p-2.5 shadow-xs">
      {childId ? buildChild(childId) : renderChildList(props.children, buildChild)}
    </div>
  );
}

export function A2uiDividerView({ props }: { props: DataRecord }) {
  const axis = readStr(props, ["axis", "orientation"]).toLowerCase();

  if (axis === "vertical") {
    return (
      <div
        role="separator"
        aria-orientation="vertical"
        className="mx-1 w-px self-stretch bg-border"
      />
    );
  }

  return <hr className="my-1 border-border/70" />;
}

export function A2uiIconView({ props }: { props: DataRecord }) {
  const rawName = readStr(props, ["name", "icon"]).toLowerCase().replaceAll("_", "");
  const cls = "size-3.5 shrink-0 text-muted-foreground";

  switch (rawName) {
    case "trash":
    case "delete":
      return <Trash2Icon className={cls} aria-hidden="true" />;
    case "archive":
      return <ArchiveIcon className={cls} aria-hidden="true" />;
    case "inbox":
      return <InboxIcon className={cls} aria-hidden="true" />;
    case "mail":
    case "email":
      return <MailIcon className={cls} aria-hidden="true" />;
    case "send":
      return <SendIcon className={cls} aria-hidden="true" />;
    case "star":
      return <StarIcon className={cls} aria-hidden="true" />;
    case "search":
      return <SearchIcon className={cls} aria-hidden="true" />;
    case "settings":
      return <SettingsIcon className={cls} aria-hidden="true" />;
    case "check":
      return <CheckIcon className={cls} aria-hidden="true" />;
    case "checkcircle":
    case "success":
      return <CheckCircle2Icon className={cls} aria-hidden="true" />;
    case "warning":
    case "error":
      return <AlertTriangleIcon className={cls} aria-hidden="true" />;
    case "close":
      return <XIcon className={cls} aria-hidden="true" />;
    case "add":
    case "plus":
      return <PlusIcon className={cls} aria-hidden="true" />;
    case "edit":
      return <Edit3Icon className={cls} aria-hidden="true" />;
    case "folder":
      return <FolderIcon className={cls} aria-hidden="true" />;
    case "tag":
      return <TagIcon className={cls} aria-hidden="true" />;
    case "filter":
      return <FilterIcon className={cls} aria-hidden="true" />;
    case "calendar":
    case "calendartoday":
      return <CalendarIcon className={cls} aria-hidden="true" />;
    case "clock":
    case "event":
      return <ClockIcon className={cls} aria-hidden="true" />;
    case "download":
      return <DownloadIcon className={cls} aria-hidden="true" />;
    case "refresh":
      return <RefreshCwIcon className={cls} aria-hidden="true" />;
    case "lock":
      return <LockIcon className={cls} aria-hidden="true" />;
    case "share":
      return <Share2Icon className={cls} aria-hidden="true" />;
    case "help":
      return <HelpCircleIcon className={cls} aria-hidden="true" />;
    case "file":
    case "document":
      return <FileTextIcon className={cls} aria-hidden="true" />;
    case "info":
      return <InfoIcon className={cls} aria-hidden="true" />;
    default:
      return <SparklesIcon className={cls} aria-hidden="true" />;
  }
}

export function A2uiCheckBoxView({ props }: { props: DataRecord }) {
  const label = readStr(props, ["label", "text", "title"]);

  const initial = isBoolean(props.value)
    ? props.value
    : isBoolean(props.checked)
      ? props.checked
      : false;

  const [checked, setChecked] = React.useState(initial);

  return (
    <Checkbox
      checked={checked}
      onCheckedChange={(next) => setChecked(Boolean(next))}
      label={label || undefined}
      labelClassName="text-xs text-foreground"
    />
  );
}

export function A2uiTextFieldView({ props }: { props: DataRecord }) {
  const label = readStr(props, ["label", "title"]);
  const placeholder = readStr(props, ["placeholder"]);
  const variant = readStr(props, ["variant"]).toLowerCase();
  const initial = readStr(props, ["value", "defaultValue", "text"]);
  const [val, setVal] = React.useState(initial);
  const inputId = React.useId();
  const isLong = variant === "longtext" || variant === "multiline" || props.multiline === true;

  const inputType =
    variant === "obscured" || variant === "password"
      ? "password"
      : variant === "number"
        ? "number"
        : "text";

  return (
    <div className="space-y-1">
      {label && (
        <label htmlFor={inputId} className="block text-[11px] font-medium text-muted-foreground">
          {label}
        </label>
      )}
      {isLong ? (
        <Textarea
          id={inputId}
          value={val}
          placeholder={placeholder}
          onChange={(e) => setVal(e.target.value)}
          className="min-h-14 text-xs"
        />
      ) : (
        <Input
          id={inputId}
          type={inputType}
          value={val}
          placeholder={placeholder}
          onChange={(e) => setVal(e.target.value)}
          className="h-7 text-xs"
        />
      )}
    </div>
  );
}

interface ChoiceOption {
  label: string;
  value: string;
}

function normalizeChoiceOptions(raw: DataValue): ChoiceOption[] {
  if (!Array.isArray(raw)) {
    return [];
  }

  const out: ChoiceOption[] = [];

  for (const item of raw) {
    if (isString(item) && item.trim().length > 0) {
      out.push({ label: item.trim(), value: item.trim() });
    } else if (isDataRecord(item)) {
      const value = readStr(item, ["value", "id", "label", "text", "title"]);
      const label = readStr(item, ["label", "text", "title", "value", "id"]);

      if (value || label) {
        out.push({ label: label || value, value: value || label });
      }
    }
  }

  return out;
}

function normalizeChoiceValues(raw: DataValue): string[] {
  if (Array.isArray(raw)) {
    return raw.filter((v): v is string => isString(v) && v.trim().length > 0);
  }

  if (isString(raw) && raw.trim().length > 0) {
    return [raw.trim()];
  }

  return [];
}

export function A2uiChoicePickerView({ props }: { props: DataRecord }) {
  const label = readStr(props, ["label", "title"]);
  const options = normalizeChoiceOptions(props.options ?? props.choices ?? props.items);
  const isMulti = readStr(props, ["variant"]).toLowerCase() === "multipleselection";

  const [selected, setSelected] = React.useState<string[]>(() =>
    normalizeChoiceValues(props.value ?? props.selected),
  );

  const toggle = (val: string) => {
    setSelected((prev) => {
      if (isMulti) {
        return prev.includes(val) ? prev.filter((item) => item !== val) : [...prev, val];
      }

      return [val];
    });
  };

  return (
    <div className="space-y-1.5">
      {label && <p className="text-[11px] font-medium text-muted-foreground">{label}</p>}
      <div className="flex flex-wrap gap-1.5">
        {options.map((opt) => {
          const active = selected.includes(opt.value);

          return (
            <button
              key={opt.value}
              type="button"
              aria-pressed={active}
              onClick={() => toggle(opt.value)}
              className={`rounded-md border px-2 py-1 text-[11px] transition-colors ${
                active
                  ? "border-primary bg-primary/10 font-medium text-primary"
                  : "border-border bg-background text-foreground hover:bg-accent"
              }`}
            >
              {opt.label}
            </button>
          );
        })}
      </div>
    </div>
  );
}

interface NormalizedTabItem {
  key: string;
  label: string;
  childId: string;
}

function normalizeTabItems(props: DataRecord): NormalizedTabItem[] {
  const raw = Array.isArray(props.tabs)
    ? props.tabs
    : Array.isArray(props.tabItems)
      ? props.tabItems
      : [];

  const out: NormalizedTabItem[] = [];

  for (const [idx, item] of raw.entries()) {
    if (!isDataRecord(item)) {
      continue;
    }

    const label = readStr(item, ["title", "label", "name"]) || `Tab ${idx + 1}`;
    const childId = readStr(item, ["child", "content"]);
    out.push({ key: `tab-${idx}`, label, childId });
  }

  return out;
}

export function A2uiTabsView({
  props,
  buildChild,
}: {
  props: DataRecord;
  buildChild: BuildChildFn;
}) {
  const items = normalizeTabItems(props);

  if (items.length === 0) {
    return null;
  }

  const firstKey = items[0]?.key ?? "tab-0";

  return (
    <Tabs defaultValue={firstKey} className="w-full gap-1.5">
      <TabsList className="h-7 w-full justify-start overflow-x-auto">
        {items.map((item) => (
          <TabsTrigger key={item.key} value={item.key} className="px-2 text-[11px]">
            {item.label}
          </TabsTrigger>
        ))}
      </TabsList>
      {items.map((item) => (
        <TabsContent key={item.key} value={item.key} className="pt-1 text-xs">
          {item.childId ? buildChild(item.childId) : null}
        </TabsContent>
      ))}
    </Tabs>
  );
}

export function A2uiDateTimeInputView({ props }: { props: DataRecord }) {
  const label = readStr(props, ["label", "title"]);
  const initial = readStr(props, ["value"]);
  const enableDate = props.enableDate !== false;
  const enableTime = props.enableTime === true;
  const [val, setVal] = React.useState(initial);
  const inputId = React.useId();
  const inputType = enableDate && enableTime ? "datetime-local" : enableTime ? "time" : "date";

  return (
    <div className="space-y-1">
      {label && (
        <label htmlFor={inputId} className="block text-[11px] font-medium text-muted-foreground">
          {label}
        </label>
      )}
      <Input
        id={inputId}
        type={inputType}
        value={val}
        onChange={(e) => setVal(e.target.value)}
        className="h-7 text-xs"
      />
    </div>
  );
}

export function A2uiSliderView({ props }: { props: DataRecord }) {
  const label = readStr(props, ["label", "title"]);
  const min = readNum(props, "min", 0);
  const max = Math.max(min + 1, readNum(props, "max", 100));
  const initial = readNum(props, "value", min);
  const steps = readNum(props, "steps", 0);
  const step = steps > 0 ? (max - min) / steps : 1;
  const [val, setVal] = React.useState(initial);
  const inputId = React.useId();

  return (
    <div className="space-y-1">
      <div className="flex items-center justify-between text-[11px]">
        <label htmlFor={inputId} className="font-medium text-muted-foreground">
          {label || "数值"}
        </label>
        <span className="tabular-nums text-foreground">{val}</span>
      </div>
      <input
        id={inputId}
        type="range"
        min={min}
        max={max}
        step={step}
        value={val}
        onChange={(e) => setVal(Number(e.target.value))}
        className="h-1.5 w-full cursor-pointer accent-primary"
      />
    </div>
  );
}

export function A2uiModalView({
  props,
  buildChild,
}: {
  props: DataRecord;
  buildChild: BuildChildFn;
}) {
  const triggerId = readStr(props, ["trigger"]);
  const contentId = readStr(props, ["content"]);

  if (!triggerId && !contentId) {
    return null;
  }

  return (
    <Dialog>
      <DialogTrigger render={<div className="inline-flex" />}>
        {triggerId ? buildChild(triggerId) : null}
      </DialogTrigger>
      <DialogContent className="max-w-md p-4">
        {contentId ? buildChild(contentId) : null}
      </DialogContent>
    </Dialog>
  );
}
