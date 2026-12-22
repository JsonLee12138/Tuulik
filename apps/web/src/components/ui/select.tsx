"use client";

import * as React from "react";
import { Select as SelectPrimitive } from "@animate-ui/react/primitives/base-ui/select";
import { CheckIcon, ChevronDownIcon, ChevronUpIcon, XIcon } from "lucide-react";
import { Button, buttonVariants } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Spinner } from "@/components/ui/spinner";
import { Tag } from "@/components/ui/tag";
import {
  decodeOptionKey,
  encodeOptionKey,
  isNormalizedOptionGroup,
  useOptionsSource,
  type AsyncOptionsLoader,
  type NormalizedOption,
  type OptionFieldNames,
  type OptionFilterFn,
  type OptionItem,
  type OptionPrimitive,
  type OptionsInput,
} from "@/lib/options";
import { cn, isString } from "@/lib/utils";

const SelectRoot = SelectPrimitive.Root;

function SelectGroup({ className, ...props }: SelectPrimitive.Group.Props) {
  return (
    <SelectPrimitive.Group
      data-slot="select-group"
      className={cn("scroll-my-1 p-1", className)}
      {...props}
    />
  );
}

function SelectValue({ className, ...props }: SelectPrimitive.Value.Props) {
  return (
    <SelectPrimitive.Value
      data-slot="select-value"
      className={cn("flex flex-1 text-left", className)}
      {...props}
    />
  );
}

function SelectTrigger({
  className,
  size = "default",
  children,
  ...props
}: SelectPrimitive.Trigger.Props & {
  size?: "sm" | "default";
}) {
  return (
    <SelectPrimitive.Trigger
      data-slot="select-trigger"
      data-size={size}
      className={cn(
        buttonVariants({ variant: "control", size }),
        "group/select-trigger flex w-fit justify-between gap-1.5 py-1 pr-2 pl-2.5 text-sm data-placeholder:text-muted-foreground data-[size=sm]:rounded-[min(var(--radius-md),10px)] *:data-[slot=select-value]:line-clamp-1 *:data-[slot=select-value]:flex *:data-[slot=select-value]:items-center *:data-[slot=select-value]:gap-1.5",
        className,
      )}
      {...props}
    >
      {children}
      <SelectPrimitive.Icon
        render={
          <span
            data-slot="select-trigger-icon"
            className={cn(
              buttonVariants({ variant: "plain", size: "icon-xs" }),
              "pointer-events-none size-5 rounded-sm group-hover/select-trigger:text-foreground [&_svg:not([class*='size-'])]:size-4",
            )}
          />
        }
      >
        <ChevronDownIcon aria-hidden="true" />
      </SelectPrimitive.Icon>
    </SelectPrimitive.Trigger>
  );
}

export interface SelectContentProps
  extends
    SelectPrimitive.Popup.Props,
    Pick<
      SelectPrimitive.Positioner.Props,
      "align" | "alignOffset" | "side" | "sideOffset" | "alignItemWithTrigger" | "anchor"
    > {
  header?: React.ReactNode;
  footer?: React.ReactNode;
  renderPopup?: (menu: React.ReactNode) => React.ReactNode;
}

function SelectContent({
  className,
  children,
  side = "bottom",
  sideOffset = 4,
  align = "center",
  alignOffset = 0,
  alignItemWithTrigger = true,
  anchor,
  header,
  footer,
  renderPopup,
  ...props
}: SelectContentProps) {
  const listNode = (
    <>
      <SelectScrollUpButton />
      <SelectPrimitive.List>{children}</SelectPrimitive.List>
      <SelectScrollDownButton />
    </>
  );

  return (
    <SelectPrimitive.Portal>
      <SelectPrimitive.Positioner
        data-slot="select-positioner"
        side={side}
        sideOffset={sideOffset}
        align={align}
        alignOffset={alignOffset}
        alignItemWithTrigger={alignItemWithTrigger}
        anchor={anchor}
        className="isolate z-50"
      >
        <SelectPrimitive.Popup
          data-slot="select-content"
          data-align-trigger={alignItemWithTrigger}
          className={cn(
            "relative isolate z-50 max-h-(--available-height) w-(--anchor-width) min-w-36 origin-(--transform-origin) overflow-x-hidden overflow-y-auto rounded-lg bg-popover text-popover-foreground shadow-md ring-1 ring-foreground/10 data-[align-trigger=true]:animate-none",
            className,
          )}
          {...props}
        >
          {header}
          {renderPopup ? renderPopup(listNode) : listNode}
          {footer}
        </SelectPrimitive.Popup>
      </SelectPrimitive.Positioner>
    </SelectPrimitive.Portal>
  );
}

function SelectLabel({ className, ...props }: SelectPrimitive.GroupLabel.Props) {
  return (
    <SelectPrimitive.GroupLabel
      data-slot="select-label"
      className={cn("px-1.5 py-1 text-xs text-muted-foreground", className)}
      {...props}
    />
  );
}

function SelectItem({ className, children, ...props }: SelectPrimitive.Item.Props) {
  return (
    <SelectPrimitive.Item
      data-slot="select-item"
      className={cn(
        "relative flex w-full cursor-default items-center gap-1.5 rounded-md py-1 pr-8 pl-1.5 text-sm outline-hidden select-none focus:bg-accent focus:text-accent-foreground not-data-[variant=destructive]:focus:**:text-accent-foreground data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4 *:[span]:last:flex *:[span]:last:items-center *:[span]:last:gap-2",
        className,
      )}
      {...props}
    >
      <SelectPrimitive.ItemText className="flex flex-1 shrink-0 gap-2 whitespace-nowrap">
        {children}
      </SelectPrimitive.ItemText>
      <SelectPrimitive.ItemIndicator
        render={
          <span className="pointer-events-none absolute right-2 flex size-4 items-center justify-center" />
        }
      >
        <CheckIcon className="pointer-events-none" />
      </SelectPrimitive.ItemIndicator>
    </SelectPrimitive.Item>
  );
}

function SelectSeparator({ className, ...props }: SelectPrimitive.Separator.Props) {
  return (
    <SelectPrimitive.Separator
      data-slot="select-separator"
      className={cn("pointer-events-none -mx-1 my-1 h-px bg-border", className)}
      {...props}
    />
  );
}

function SelectScrollUpButton({
  className,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.ScrollUpArrow>) {
  return (
    <SelectPrimitive.ScrollUpArrow
      data-slot="select-scroll-up-button"
      className={cn(
        "top-0 z-10 flex w-full cursor-default items-center justify-center bg-popover py-1 [&_svg:not([class*='size-'])]:size-4",
        className,
      )}
      {...props}
    >
      <ChevronUpIcon />
    </SelectPrimitive.ScrollUpArrow>
  );
}

function SelectScrollDownButton({
  className,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.ScrollDownArrow>) {
  return (
    <SelectPrimitive.ScrollDownArrow
      data-slot="select-scroll-down-button"
      className={cn(
        "bottom-0 z-10 flex w-full cursor-default items-center justify-center bg-popover py-1 [&_svg:not([class*='size-'])]:size-4",
        className,
      )}
      {...props}
    >
      <ChevronDownIcon />
    </SelectPrimitive.ScrollDownArrow>
  );
}

export type SelectOpenChangeEventDetails = Parameters<
  NonNullable<SelectPrimitive.Root.Props<string, boolean>["onOpenChange"]>
>[1];

export interface SelectCompoundProps<
  Value = string,
  Multiple extends boolean | undefined = false,
> extends SelectPrimitive.Root.Props<Value, Multiple> {
  options?: never;
  loadOptions?: never;
}

export interface SelectShorthandBaseProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> extends Omit<
  SelectPrimitive.Root.Props<string, boolean>,
  "value" | "defaultValue" | "onValueChange" | "items" | "children" | "multiple"
> {
  children?: never;
  options?: OptionsInput<TValue, TRaw>;
  loadOptions?: AsyncOptionsLoader<TValue, TRaw>;
  loadOnOpen?: boolean;
  loading?: boolean;
  loadingText?: React.ReactNode;
  emptyText?: React.ReactNode;
  fieldNames?: OptionFieldNames;
  placeholder?: string;
  size?: "sm" | "default";
  clearable?: boolean;
  onClear?: () => void;
  clearIcon?: React.ReactNode;
  clearLabel?: string;
  searchable?: boolean;
  searchPlaceholder?: string;
  filterOption?: boolean | OptionFilterFn<TValue, TRaw>;
  onSearch?: (query: string) => void;
  searchDebounceMs?: number;
  className?: string;
  "data-slot"?: string;
  "aria-label"?: string;
  "aria-labelledby"?: string;
  "aria-describedby"?: string;
  "aria-invalid"?: React.ComponentProps<typeof SelectTrigger>["aria-invalid"];
  onBlur?: React.FocusEventHandler<HTMLButtonElement>;
  renderOption?: (option: NormalizedOption<TValue, TRaw>) => React.ReactNode;
  renderPopup?: (menu: React.ReactNode) => React.ReactNode;
  triggerProps?: Omit<React.ComponentProps<typeof SelectTrigger>, "id" | "size" | "children">;
  contentProps?: Omit<SelectContentProps, "children" | "header" | "footer" | "renderPopup">;
}

export interface SelectRenderTagContext<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> {
  option: NormalizedOption<TValue, TRaw>;
  disabled: boolean;
  onRemove: () => void;
}

export interface SelectShorthandSingleProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> extends SelectShorthandBaseProps<TValue, TRaw> {
  multiple?: false;
  value?: TValue | null;
  defaultValue?: TValue | null;
  onValueChange?: (
    value: TValue | null,
    eventDetails?: SelectPrimitive.Root.ChangeEventDetails,
  ) => void;
  renderLabel?: (option: NormalizedOption<TValue, TRaw>) => React.ReactNode;
  maxTagCount?: never;
  renderTag?: never;
  renderMaxTag?: never;
}

export interface SelectShorthandMultipleProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> extends SelectShorthandBaseProps<TValue, TRaw> {
  multiple: true;
  value?: ReadonlyArray<TValue>;
  defaultValue?: ReadonlyArray<TValue>;
  onValueChange?: (value: TValue[], eventDetails?: SelectPrimitive.Root.ChangeEventDetails) => void;
  renderLabel?: (options: Array<NormalizedOption<TValue, TRaw>>) => React.ReactNode;
  maxTagCount?: number;
  renderTag?: (ctx: SelectRenderTagContext<TValue, TRaw>) => React.ReactNode;
  renderMaxTag?: (omittedOptions: Array<NormalizedOption<TValue, TRaw>>) => React.ReactNode;
}

export type SelectShorthandProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> = SelectShorthandSingleProps<TValue, TRaw> | SelectShorthandMultipleProps<TValue, TRaw>;

export type SelectProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
  Multiple extends boolean | undefined = false,
> = SelectCompoundProps<string, Multiple> | SelectShorthandProps<TValue, TRaw>;

interface SelectImplProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
  Value = string,
  Multiple extends boolean | undefined = false,
> extends Omit<
  SelectPrimitive.Root.Props<Value, Multiple>,
  | "value"
  | "defaultValue"
  | "onValueChange"
  | "items"
  | "children"
  | "multiple"
  | "isItemEqualToValue"
  | "itemToStringLabel"
  | "itemToStringValue"
> {
  /** Data-driven option list (`string[]`, `{ label, value }[]`, groups, or a Zod enum/literal-union schema). */
  options?: OptionsInput<TValue, TRaw>;
  /** Async option loader supporting initial fetch and search-driven reloading. */
  loadOptions?: AsyncOptionsLoader<TValue, TRaw>;
  /** Defer initial `loadOptions` execution until the select popup opens. */
  loadOnOpen?: boolean;
  /** Controlled loading state shown inside the select popup. */
  loading?: boolean;
  /** Content shown alongside the popup spinner while loading options. */
  loadingText?: React.ReactNode;
  /** Content shown inside the popup when no options match. */
  emptyText?: React.ReactNode;
  /** Maps custom object keys when passing non-standard option records. */
  fieldNames?: OptionFieldNames;
  /** Option items array or record used in compound JSX mode. */
  items?: SelectPrimitive.Root.Props<Value, Multiple>["items"];
  /** Enables selecting multiple options with removable `Tag` chips. */
  multiple?: Multiple | boolean;
  /** Controlled selected value (or array of values when `multiple` is `true`). */
  value?:
    | TValue
    | ReadonlyArray<TValue>
    | SelectPrimitive.Root.Props<Value, Multiple>["value"]
    | null;
  /** Uncontrolled initial selected value (or array of values when `multiple` is `true`). */
  defaultValue?:
    | TValue
    | ReadonlyArray<TValue>
    | SelectPrimitive.Root.Props<Value, Multiple>["defaultValue"]
    | null;
  /** Callback fired when the selected value or values change. */
  onValueChange?:
    | ((value: TValue | null, eventDetails?: SelectPrimitive.Root.ChangeEventDetails) => void)
    | ((value: TValue[], eventDetails?: SelectPrimitive.Root.ChangeEventDetails) => void)
    | SelectPrimitive.Root.Props<Value, Multiple>["onValueChange"];
  isItemEqualToValue?:
    | SelectPrimitive.Root.Props<Value, Multiple>["isItemEqualToValue"]
    | SelectPrimitive.Root.Props<string, boolean>["isItemEqualToValue"];
  itemToStringLabel?:
    | SelectPrimitive.Root.Props<Value, Multiple>["itemToStringLabel"]
    | SelectPrimitive.Root.Props<string, boolean>["itemToStringLabel"];
  itemToStringValue?:
    | SelectPrimitive.Root.Props<Value, Multiple>["itemToStringValue"]
    | SelectPrimitive.Root.Props<string, boolean>["itemToStringValue"];
  /** Placeholder text displayed when nothing is selected. */
  placeholder?: string;
  /** Trigger height variant. */
  size?: "sm" | "default";
  /** Shows a clear button inside the trigger when a selection is present. */
  clearable?: boolean;
  /** Callback fired when the selection is cleared via the clear button. */
  onClear?: () => void;
  /** Custom icon rendered inside the clear button. */
  clearIcon?: React.ReactNode;
  /** Accessible label for the clear button. */
  clearLabel?: string;
  /** Renders a search input inside the popup header to filter options. */
  searchable?: boolean;
  /** Placeholder text for the popup search input. */
  searchPlaceholder?: string;
  /** Client-side filter toggle or custom predicate applied on search input changes. */
  filterOption?: boolean | OptionFilterFn<TValue, TRaw>;
  /** Callback fired when the search input changes. */
  onSearch?: (query: string) => void;
  /** Debounce duration (ms) for async `loadOptions` search requests. */
  searchDebounceMs?: number;
  /** Maximum number of selected tags rendered before collapsing extras into `+N`. */
  maxTagCount?: number;
  /** Custom renderer for each option item in the popup list. */
  renderOption?: (option: NormalizedOption<TValue, TRaw>) => React.ReactNode;
  /** Custom renderer for the selected value summary inside the trigger. */
  renderLabel?:
    | ((option: NormalizedOption<TValue, TRaw>) => React.ReactNode)
    | ((options: Array<NormalizedOption<TValue, TRaw>>) => React.ReactNode);
  /** Custom renderer for each selected tag chip in `multiple` mode. */
  renderTag?: (ctx: SelectRenderTagContext<TValue, TRaw>) => React.ReactNode;
  /** Custom renderer for the `+N` overflow tag when exceeding `maxTagCount`. */
  renderMaxTag?: (omittedOptions: Array<NormalizedOption<TValue, TRaw>>) => React.ReactNode;
  /** Wraps or decorates the popup option menu container. */
  renderPopup?: (menu: React.ReactNode) => React.ReactNode;
  /** Disables interaction on the select trigger and items. */
  disabled?: boolean;
  /** Marks the select control as read-only. */
  readOnly?: boolean;
  /** Custom CSS class name applied to the outer wrapper or trigger. */
  className?: string;
  /** Compound `<SelectTrigger>` and `<SelectContent>` children when not using data-driven `options`. */
  children?: React.ReactNode;
}

function isSelectShorthandProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
  Value = string,
  Multiple extends boolean | undefined = false,
>(
  props: SelectImplProps<TValue, TRaw, Value, Multiple>,
): props is SelectShorthandProps<TValue, TRaw> {
  return (
    props.children === undefined && (props.options !== undefined || props.loadOptions !== undefined)
  );
}

function SelectShorthand<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(props: SelectShorthandProps<TValue, TRaw>) {
  const {
    options,
    loadOptions,
    loadOnOpen = false,
    loading,
    loadingText = "Loading...",
    emptyText = "No options",
    fieldNames,
    placeholder,
    size = "default",
    clearable = false,
    onClear,
    clearIcon,
    clearLabel = "Clear selection",
    searchable = false,
    searchPlaceholder = "Search...",
    filterOption,
    onSearch,
    searchDebounceMs,
    className,
    "data-slot": wrapperDataSlot = "select-wrapper",
    "aria-label": ariaLabel,
    "aria-labelledby": ariaLabelledBy,
    "aria-describedby": ariaDescribedBy,
    "aria-invalid": ariaInvalid,
    onBlur,
    renderOption,
    renderPopup,
    triggerProps,
    contentProps,
    id,
    disabled,
    readOnly,
    open,
    defaultOpen,
    onOpenChange,
    multiple,
    value,
    defaultValue,
    onValueChange: _onValueChange,
    renderLabel: _renderLabel,
    maxTagCount,
    renderTag,
    renderMaxTag,
    ...rootRest
  } = props;

  const wrapperRef = React.useRef<HTMLDivElement | null>(null);
  const [isHovered, setIsHovered] = React.useState(false);
  const [isOpen, setIsOpen] = React.useState(Boolean(defaultOpen));
  const [searchQuery, setSearchQuery] = React.useState("");

  const resolvedOpen = open !== undefined ? open : isOpen;

  const {
    entries,
    flatOptions,
    optionByKey,
    optionByValue,
    loading: isLoading,
  } = useOptionsSource<TValue, TRaw>({
    options,
    loadOptions,
    query: searchQuery,
    enabled: loadOnOpen ? resolvedOpen : true,
    loading,
    fieldNames,
    filterOption,
    searchDebounceMs,
  });

  const isControlled = value !== undefined;
  const isMultiple = multiple === true;

  const [uncontrolledSingleKey, setUncontrolledSingleKey] = React.useState<string | null>(() =>
    !isMultiple && !Array.isArray(defaultValue)
      ? encodeOptionKey(defaultValue, optionByValue)
      : null,
  );

  const [uncontrolledMultiKeys, setUncontrolledMultiKeys] = React.useState<string[]>(() =>
    isMultiple && Array.isArray(defaultValue)
      ? defaultValue
          .map((item) => encodeOptionKey(item, optionByValue))
          .filter((k): k is string => k !== null)
      : [],
  );

  const activeSingleKey = !isMultiple
    ? isControlled
      ? !Array.isArray(value)
        ? encodeOptionKey(value, optionByValue)
        : null
      : uncontrolledSingleKey
    : null;

  const activeMultiKeys = React.useMemo(() => {
    if (!isMultiple) {
      return [];
    }

    if (!isControlled) {
      return uncontrolledMultiKeys;
    }

    return Array.isArray(value)
      ? value
          .map((item) => encodeOptionKey(item, optionByValue))
          .filter((k): k is string => k !== null)
      : [];
  }, [isMultiple, isControlled, value, uncontrolledMultiKeys, optionByValue]);

  const selectItems = React.useMemo(
    () =>
      Array.from(optionByKey.values()).map((opt) => ({
        value: opt.key,
        label: opt.textLabel,
      })),
    [optionByKey],
  );

  const hasSelection = isMultiple
    ? activeMultiKeys.length > 0
    : activeSingleKey !== null && activeSingleKey.length > 0;

  const showClear = Boolean(clearable && hasSelection && !disabled && !readOnly);

  const handleOpenChange = (nextOpen: boolean, eventDetails: SelectOpenChangeEventDetails) => {
    if (open === undefined) {
      setIsOpen(nextOpen);
    }

    if (!nextOpen && searchQuery) {
      setSearchQuery("");
      onSearch?.("");
    }

    onOpenChange?.(nextOpen, eventDetails);
  };

  const handleClear = () => {
    setIsHovered(false);

    if (props.multiple) {
      if (!isControlled) {
        setUncontrolledMultiKeys([]);
      }

      props.onValueChange?.([]);
    } else {
      if (!isControlled) {
        setUncontrolledSingleKey(null);
      }

      props.onValueChange?.(null);
    }

    onClear?.();
  };

  const removeMultiKey = (targetKey: string) => {
    if (disabled || readOnly) {
      return;
    }

    const nextKeys = activeMultiKeys.filter((key) => key !== targetKey);

    if (!isControlled) {
      setUncontrolledMultiKeys(nextKeys);
    }

    if (props.multiple) {
      props.onValueChange?.(nextKeys.map((key) => decodeOptionKey(key, optionByKey)));
    }
  };

  const resolveOptionByKey = (key: string): NormalizedOption<TValue, TRaw> => {
    const existing = optionByKey.get(key);

    if (existing) {
      return existing;
    }

    return {
      key,
      label: key,
      textLabel: key,
      // SAFETY: Unmatched key falls back to `TValue` until options finish loading.
      value: key as TValue,
      disabled: false,
      raw: undefined,
    };
  };

  const renderSelectValueContent = () => {
    if (props.multiple) {
      return (
        <SelectValue placeholder={placeholder}>
          {(rawVal) => {
            const keys = Array.isArray(rawVal) ? rawVal.filter(isString) : [];

            if (keys.length === 0) {
              return placeholder ?? null;
            }

            const selectedOpts = keys.map(resolveOptionByKey);

            if (props.renderLabel) {
              return props.renderLabel(selectedOpts);
            }

            const hasMax = maxTagCount !== undefined && maxTagCount >= 0;
            const visibleOpts = hasMax ? selectedOpts.slice(0, maxTagCount) : selectedOpts;
            const omittedOpts = hasMax ? selectedOpts.slice(maxTagCount) : [];

            return (
              <div className="flex flex-wrap items-center gap-1">
                {visibleOpts.map((opt) => (
                  <Tag
                    key={opt.key}
                    data-slot="select-tag"
                    size="sm"
                    variant="default"
                    removable={false}
                  >
                    {opt.label}
                  </Tag>
                ))}
                {omittedOpts.length > 0 && (
                  <Tag
                    data-slot="select-tag-overflow"
                    size="sm"
                    variant="default"
                    removable={false}
                    className="bg-muted/70 text-muted-foreground"
                  >
                    {renderMaxTag ? renderMaxTag(omittedOpts) : `+${omittedOpts.length}`}
                  </Tag>
                )}
              </div>
            );
          }}
        </SelectValue>
      );
    }

    if (props.renderLabel) {
      const singleRenderLabel = props.renderLabel;

      return (
        <SelectValue placeholder={placeholder}>
          {(rawVal) => {
            if (rawVal === null || rawVal === undefined || rawVal === "") {
              return placeholder ?? null;
            }

            const key = isString(rawVal) ? rawVal : String(rawVal);

            return singleRenderLabel(resolveOptionByKey(key));
          }}
        </SelectValue>
      );
    }

    return <SelectValue placeholder={placeholder} />;
  };

  const renderSelectOption = (opt: NormalizedOption<TValue, TRaw>) => (
    <SelectItem key={opt.key} value={opt.key} disabled={opt.disabled}>
      {renderOption ? renderOption(opt) : opt.label}
    </SelectItem>
  );

  const searchHeader = searchable ? (
    <div
      className="border-b border-border/60 p-1.5"
      onKeyDown={(event) => {
        if (event.key !== "Escape" && event.key !== "ArrowDown" && event.key !== "ArrowUp") {
          event.stopPropagation();
        }
      }}
    >
      <Input
        type="search"
        clearable
        value={searchQuery}
        placeholder={searchPlaceholder}
        aria-label={searchPlaceholder}
        onChange={(event) => {
          const next = event.target.value;
          setSearchQuery(next);
          onSearch?.(next);
        }}
        onClear={() => {
          setSearchQuery("");
          onSearch?.("");
        }}
      />
    </div>
  ) : undefined;

  const popupHeader =
    searchable || isLoading ? (
      <>
        {searchHeader}
        {isLoading && (
          <div
            data-slot="select-loading"
            role="status"
            className={cn(
              "flex items-center gap-2 text-muted-foreground",
              flatOptions.length === 0
                ? "justify-center px-2 py-3 text-sm"
                : "border-b border-border/60 px-2.5 py-1.5 text-xs",
            )}
          >
            <Spinner
              className={cn(flatOptions.length === 0 ? "size-3.5" : "size-3", "shrink-0")}
              aria-hidden="true"
              role={undefined}
            />
            <span>{loadingText}</span>
          </div>
        )}
      </>
    ) : undefined;

  const popupBody =
    isLoading && flatOptions.length === 0 ? null : flatOptions.length === 0 ? (
      <div className="px-2 py-1.5 text-sm text-muted-foreground">{emptyText}</div>
    ) : (
      entries.map((entry) => {
        if (isNormalizedOptionGroup(entry)) {
          return (
            <SelectGroup key={entry.key}>
              <SelectLabel>{entry.label}</SelectLabel>
              {entry.options.map(renderSelectOption)}
            </SelectGroup>
          );
        }

        return renderSelectOption(entry);
      })
    );

  const useMultiTagBox = isMultiple && !props.renderLabel;
  const selectedMultiOpts = useMultiTagBox ? activeMultiKeys.map(resolveOptionByKey) : [];
  const hasMaxTag = maxTagCount !== undefined && maxTagCount >= 0;
  const visibleMultiOpts = hasMaxTag ? selectedMultiOpts.slice(0, maxTagCount) : selectedMultiOpts;
  const omittedMultiOpts = hasMaxTag ? selectedMultiOpts.slice(maxTagCount) : [];

  const triggerNode = useMultiTagBox ? (
    <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1">
      {visibleMultiOpts.map((opt) =>
        renderTag ? (
          <React.Fragment key={opt.key}>
            {renderTag({
              option: opt,
              disabled: Boolean(disabled || opt.disabled),
              onRemove: () => removeMultiKey(opt.key),
            })}
          </React.Fragment>
        ) : (
          <Tag
            key={opt.key}
            data-slot="select-tag"
            size="sm"
            variant="default"
            removable={!disabled && !readOnly && !opt.disabled}
            disabled={Boolean(disabled || opt.disabled)}
            readOnly={Boolean(readOnly)}
            removeLabel={`Remove ${opt.textLabel}`}
            onRemove={() => removeMultiKey(opt.key)}
            className="max-w-40"
          >
            <span className="truncate">{opt.label}</span>
          </Tag>
        ),
      )}
      {omittedMultiOpts.length > 0 && (
        <Tag
          data-slot="select-tag-overflow"
          size="sm"
          variant="default"
          removable={false}
          className="bg-muted/70 text-muted-foreground"
        >
          {renderMaxTag ? renderMaxTag(omittedMultiOpts) : `+${omittedMultiOpts.length}`}
        </Tag>
      )}
      <SelectPrimitive.Trigger
        id={id}
        data-slot="select-trigger"
        data-size={size}
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        aria-describedby={ariaDescribedBy}
        aria-invalid={ariaInvalid}
        onBlur={onBlur}
        {...triggerProps}
        className={cn(
          "group/select-trigger inline-flex min-h-5 min-w-6 flex-1 items-center justify-between gap-1 text-left text-sm font-normal outline-none select-none disabled:cursor-not-allowed",
          showClear &&
            "[&>[data-slot=select-trigger-icon]]:transition-opacity [&>[data-slot=select-trigger-icon]]:duration-150 group-hover/clearable:[&>[data-slot=select-trigger-icon]]:opacity-0 group-focus-within/clearable:[&>[data-slot=select-trigger-icon]]:opacity-0 group-data-[hovered=true]/clearable:[&>[data-slot=select-trigger-icon]]:opacity-0 [@media(hover:none)]:[&>[data-slot=select-trigger-icon]]:opacity-0",
          triggerProps?.className,
        )}
      >
        {selectedMultiOpts.length === 0 ? (
          <span className="truncate text-muted-foreground">{placeholder}</span>
        ) : (
          <span className="sr-only">
            {selectedMultiOpts.map((opt) => opt.textLabel).join(", ")}
          </span>
        )}
        <SelectPrimitive.Icon
          render={
            <span
              data-slot="select-trigger-icon"
              className={cn(
                buttonVariants({ variant: "plain", size: "icon-xs" }),
                "pointer-events-none ml-auto size-5 rounded-sm group-hover/select-trigger:text-foreground [&_svg:not([class*='size-'])]:size-4",
              )}
            />
          }
        >
          <ChevronDownIcon aria-hidden="true" />
        </SelectPrimitive.Icon>
      </SelectPrimitive.Trigger>
    </div>
  ) : (
    <SelectTrigger
      id={id}
      size={size}
      aria-label={ariaLabel}
      aria-labelledby={ariaLabelledBy}
      aria-describedby={ariaDescribedBy}
      aria-invalid={ariaInvalid}
      onBlur={onBlur}
      {...triggerProps}
      className={cn(
        "w-full",
        isMultiple &&
          activeMultiKeys.length > 0 &&
          "py-1 data-[size=default]:h-auto data-[size=default]:min-h-8 data-[size=sm]:h-auto data-[size=sm]:min-h-7 *:data-[slot=select-value]:line-clamp-none *:data-[slot=select-value]:flex-wrap",
        showClear &&
          "[&>[data-slot=select-trigger-icon]]:transition-opacity [&>[data-slot=select-trigger-icon]]:duration-150 group-hover/clearable:[&>[data-slot=select-trigger-icon]]:opacity-0 group-focus-within/clearable:[&>[data-slot=select-trigger-icon]]:opacity-0 group-data-[hovered=true]/clearable:[&>[data-slot=select-trigger-icon]]:opacity-0 [@media(hover:none)]:[&>[data-slot=select-trigger-icon]]:opacity-0",
        triggerProps?.className,
      )}
    >
      {renderSelectValueContent()}
    </SelectTrigger>
  );

  const contentNode = (
    <SelectContent
      alignItemWithTrigger={useMultiTagBox ? false : !searchable}
      anchor={useMultiTagBox ? wrapperRef : undefined}
      header={popupHeader}
      renderPopup={renderPopup}
      {...contentProps}
      className={cn(
        isLoading && "[&_[role=listbox]]:opacity-60 [&_[role=listbox]]:transition-opacity",
        contentProps?.className,
      )}
    >
      {popupBody}
    </SelectContent>
  );

  return (
    <div
      ref={wrapperRef}
      data-slot={wrapperDataSlot}
      data-hovered={showClear && isHovered ? "true" : undefined}
      onPointerEnter={
        showClear
          ? (event) => {
              if (event.pointerType !== "touch") {
                setIsHovered(true);
              }
            }
          : undefined
      }
      onPointerLeave={
        showClear
          ? () => {
              setIsHovered(false);
            }
          : undefined
      }
      className={cn(
        "group/clearable relative flex w-full items-center",
        useMultiTagBox &&
          cn(
            "rounded-lg border border-input bg-transparent py-1 pr-2 pl-2.5 text-sm transition-colors focus-within:border-ring focus-within:ring-3 focus-within:ring-ring/50 dark:bg-input/30 dark:hover:bg-input/50",
            size === "sm" ? "min-h-7 rounded-[min(var(--radius-md),10px)]" : "min-h-8",
            selectedMultiOpts.length > 0 && "pl-1",
            disabled && "pointer-events-none cursor-not-allowed opacity-50",
            ariaInvalid &&
              "border-destructive ring-3 ring-destructive/20 dark:border-destructive/50 dark:ring-destructive/40",
          ),
        className,
      )}
    >
      {props.multiple ? (
        <SelectRoot
          {...rootRest}
          multiple
          items={selectItems}
          disabled={disabled}
          readOnly={readOnly}
          open={open}
          defaultOpen={defaultOpen}
          onOpenChange={handleOpenChange}
          value={activeMultiKeys}
          onValueChange={(nextKeys, eventDetails) => {
            if (!isControlled) {
              setUncontrolledMultiKeys(nextKeys);
            }

            props.onValueChange?.(
              nextKeys.map((k) => decodeOptionKey(k, optionByKey)),
              eventDetails,
            );
          }}
        >
          {triggerNode}
          {contentNode}
        </SelectRoot>
      ) : (
        <SelectRoot
          {...rootRest}
          items={selectItems}
          disabled={disabled}
          readOnly={readOnly}
          open={open}
          defaultOpen={defaultOpen}
          onOpenChange={handleOpenChange}
          value={activeSingleKey}
          onValueChange={(nextKey, eventDetails) => {
            if (!isControlled) {
              setUncontrolledSingleKey(nextKey);
            }

            props.onValueChange?.(decodeOptionKey(nextKey, optionByKey), eventDetails);
          }}
        >
          {triggerNode}
          {contentNode}
        </SelectRoot>
      )}
      {showClear && (
        <Button
          type="button"
          variant="plain"
          size="icon-xs"
          data-slot="select-clear"
          aria-label={clearLabel}
          onClick={handleClear}
          className="pointer-events-none absolute inset-y-0 right-2 z-10 my-auto size-5 rounded-sm opacity-0 focus-visible:ring-1 group-hover/clearable:pointer-events-auto group-hover/clearable:opacity-100 group-focus-within/clearable:pointer-events-auto group-focus-within/clearable:opacity-100 group-data-[hovered=true]/clearable:pointer-events-auto group-data-[hovered=true]/clearable:opacity-100 [@media(hover:none)]:pointer-events-auto [@media(hover:none)]:opacity-100 [&_svg:not([class*='size-'])]:size-3.5"
        >
          {clearIcon ?? <XIcon aria-hidden="true" />}
        </Button>
      )}
    </div>
  );
}

function Select<TValue extends OptionPrimitive = OptionPrimitive, TRaw = OptionItem<TValue>>(
  props: SelectShorthandSingleProps<TValue, TRaw>,
): React.JSX.Element;
function Select<TValue extends OptionPrimitive = OptionPrimitive, TRaw = OptionItem<TValue>>(
  props: SelectShorthandMultipleProps<TValue, TRaw>,
): React.JSX.Element;
function Select<Value = string, Multiple extends boolean | undefined = false>(
  props: SelectCompoundProps<Value, Multiple>,
): React.JSX.Element;
function Select<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
  Value = string,
  Multiple extends boolean | undefined = false,
>(props: SelectImplProps<TValue, TRaw, Value, Multiple>): React.JSX.Element {
  if (isSelectShorthandProps(props)) {
    return <SelectShorthand {...props} />;
  }

  // SAFETY: Function overloads ensure `props` is `SelectCompoundProps` when shorthand condition is false.
  return <SelectRoot {...(props as SelectCompoundProps<string, Multiple>)} />;
}

export {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectScrollDownButton,
  SelectScrollUpButton,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
};
