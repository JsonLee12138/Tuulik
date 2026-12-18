"use client";

import * as React from "react";
import { Combobox as ComboboxPrimitive } from "@animate-ui/react/primitives/base-ui";
import { CheckIcon, ChevronDownIcon, XIcon } from "lucide-react";
import { buttonVariants } from "@/components/ui/button";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupButton,
  InputGroupInput,
} from "@/components/ui/input-group";
import { Spinner } from "@/components/ui/spinner";
import { Tag, tagRemoveVariants, tagVariants } from "@/components/ui/tag";
import {
  decodeOptionKey,
  encodeOptionKey,
  isNormalizedOptionGroup,
  useOptionsSource,
  type AsyncOptionsLoader,
  type NormalizedOption,
  type NormalizedOptionEntry,
  type OptionFieldNames,
  type OptionFilterFn,
  type OptionItem,
  type OptionPrimitive,
  type OptionsInput,
} from "@/lib/options";
import { cn, isNumber, isString } from "@/lib/utils";

const ComboboxRoot = ComboboxPrimitive.Root;

function ComboboxValue({ ...props }: ComboboxPrimitive.Value.Props) {
  return <ComboboxPrimitive.Value data-slot="combobox-value" {...props} />;
}

function ComboboxTrigger({
  className,
  children,
  "aria-label": ariaLabel,
  ...props
}: ComboboxPrimitive.Trigger.Props) {
  return (
    <ComboboxPrimitive.Trigger
      data-slot="combobox-trigger"
      aria-label={ariaLabel ?? (children ? undefined : "Toggle options")}
      className={cn("[&_svg:not([class*='size-'])]:size-4", className)}
      {...props}
    >
      {children}
      <ChevronDownIcon className="pointer-events-none size-4" aria-hidden="true" />
    </ComboboxPrimitive.Trigger>
  );
}

function ComboboxClear({
  className,
  clearIcon,
  onClear,
  onClick,
  tabIndex = 0,
  ariaLabel,
  "aria-label": ariaLabelProp,
  ...props
}: ComboboxPrimitive.Clear.Props & {
  clearIcon?: React.ReactNode;
  onClear?: () => void;
  ariaLabel?: string;
}) {
  return (
    <ComboboxPrimitive.Clear
      data-slot="combobox-clear"
      aria-label={ariaLabelProp ?? ariaLabel ?? "Clear selection"}
      tabIndex={tabIndex}
      className={cn(
        buttonVariants({ variant: "plain", size: "icon-xs" }),
        "size-5 rounded-sm focus-visible:ring-1 [&_svg:not([class*='size-'])]:size-3.5",
        "group-has-[input:disabled]/input-group:hidden group-has-[input[readonly]]/input-group:hidden",
        className,
      )}
      onClick={(event) => {
        onClick?.(event);

        if (
          event.defaultPrevented ||
          props.disabled ||
          event.currentTarget.disabled ||
          event.currentTarget.getAttribute("aria-disabled") === "true" ||
          event.currentTarget.closest("[data-slot=input-group]")?.querySelector("input[readonly]")
        ) {
          return;
        }

        event.stopPropagation();
        onClear?.();
      }}
      {...props}
    >
      {clearIcon ?? <XIcon className="pointer-events-none size-3.5" aria-hidden="true" />}
    </ComboboxPrimitive.Clear>
  );
}

function ComboboxInput({
  className,
  children,
  disabled,
  showTrigger = true,
  clearable,
  showClear = false,
  onClear,
  clearIcon,
  ...props
}: ComboboxPrimitive.Input.Props & {
  showTrigger?: boolean;
  clearable?: boolean;
  showClear?: boolean;
  onClear?: () => void;
  clearIcon?: React.ReactNode;
}) {
  const [isHovered, setIsHovered] = React.useState(false);
  const isClearable = Boolean(clearable ?? showClear);
  const disabledProps = disabled !== undefined ? { disabled } : {};

  return (
    <InputGroup
      data-hovered={showTrigger && isClearable && isHovered ? "true" : undefined}
      onPointerEnter={
        showTrigger && isClearable
          ? (event) => {
              if (event.pointerType !== "touch") {
                setIsHovered(true);
              }
            }
          : undefined
      }
      onPointerLeave={
        showTrigger && isClearable
          ? () => {
              setIsHovered(false);
            }
          : undefined
      }
      className={cn("w-auto", className)}
    >
      <ComboboxPrimitive.Input render={<InputGroupInput />} {...disabledProps} {...props} />
      <InputGroupAddon align="inline-end">
        {showTrigger && isClearable ? (
          <div className="relative inline-flex size-5 shrink-0 items-center justify-center">
            <InputGroupButton
              size="icon-xs"
              variant="plain"
              render={<ComboboxTrigger />}
              data-slot="input-group-button"
              className="size-5 rounded-sm transition-opacity group-has-[input:not(:disabled):not([readonly])]/input-group:group-has-data-[slot=combobox-clear]/input-group:group-hover/input-group:pointer-events-none group-has-[input:not(:disabled):not([readonly])]/input-group:group-has-data-[slot=combobox-clear]/input-group:group-hover/input-group:opacity-0 group-has-[input:not(:disabled):not([readonly])]/input-group:group-has-data-[slot=combobox-clear]/input-group:group-focus-within/input-group:pointer-events-none group-has-[input:not(:disabled):not([readonly])]/input-group:group-has-data-[slot=combobox-clear]/input-group:group-focus-within/input-group:opacity-0 group-has-[input:not(:disabled):not([readonly])]/input-group:group-has-data-[slot=combobox-clear]/input-group:group-data-[hovered=true]/input-group:pointer-events-none group-has-[input:not(:disabled):not([readonly])]/input-group:group-has-data-[slot=combobox-clear]/input-group:group-data-[hovered=true]/input-group:opacity-0 group-has-[input:not(:disabled):not([readonly])]/input-group:group-has-data-[slot=combobox-clear]/input-group:[@media(hover:none)]:pointer-events-none group-has-[input:not(:disabled):not([readonly])]/input-group:group-has-data-[slot=combobox-clear]/input-group:[@media(hover:none)]:opacity-0 data-pressed:bg-transparent"
              {...disabledProps}
            />
            <ComboboxClear
              {...disabledProps}
              onClear={onClear}
              clearIcon={clearIcon}
              className="pointer-events-none absolute inset-0 opacity-0 group-hover/input-group:pointer-events-auto group-hover/input-group:opacity-100 group-focus-within/input-group:pointer-events-auto group-focus-within/input-group:opacity-100 group-data-[hovered=true]/input-group:pointer-events-auto group-data-[hovered=true]/input-group:opacity-100 [@media(hover:none)]:pointer-events-auto [@media(hover:none)]:opacity-100"
            />
          </div>
        ) : (
          <>
            {showTrigger && (
              <InputGroupButton
                size="icon-xs"
                variant="plain"
                render={<ComboboxTrigger />}
                data-slot="input-group-button"
                className="size-5 rounded-sm data-pressed:bg-transparent"
                {...disabledProps}
              />
            )}
            {isClearable && (
              <ComboboxClear {...disabledProps} onClear={onClear} clearIcon={clearIcon} />
            )}
          </>
        )}
      </InputGroupAddon>
      {children}
    </InputGroup>
  );
}

export interface ComboboxContentProps
  extends
    Omit<ComboboxPrimitive.Popup.Props, "children">,
    Pick<
      ComboboxPrimitive.Positioner.Props,
      "side" | "align" | "sideOffset" | "alignOffset" | "anchor"
    > {
  children?: React.ReactNode;
  renderPopup?: (menu: React.ReactNode) => React.ReactNode;
}

function ComboboxContent({
  className,
  side = "bottom",
  sideOffset = 6,
  align = "start",
  alignOffset = 0,
  anchor,
  children,
  renderPopup,
  ...props
}: ComboboxContentProps) {
  return (
    <ComboboxPrimitive.Portal>
      <ComboboxPrimitive.Positioner
        side={side}
        sideOffset={sideOffset}
        align={align}
        alignOffset={alignOffset}
        anchor={anchor}
        className="isolate z-50"
      >
        <ComboboxPrimitive.Popup
          data-slot="combobox-content"
          data-chips={!!anchor}
          className={cn(
            "group/combobox-content relative max-h-(--available-height) w-(--anchor-width) max-w-(--available-width) min-w-[calc(var(--anchor-width)+--spacing(7))] origin-(--transform-origin) overflow-hidden rounded-lg bg-popover text-popover-foreground shadow-md ring-1 ring-foreground/10 data-[chips=true]:min-w-(--anchor-width) *:data-[slot=input-group]:m-1 *:data-[slot=input-group]:mb-0 *:data-[slot=input-group]:h-8 *:data-[slot=input-group]:border-input/30 *:data-[slot=input-group]:bg-input/30 *:data-[slot=input-group]:shadow-none",
            className,
          )}
          {...props}
        >
          {renderPopup ? renderPopup(children) : children}
        </ComboboxPrimitive.Popup>
      </ComboboxPrimitive.Positioner>
    </ComboboxPrimitive.Portal>
  );
}

function ComboboxList({ className, ...props }: ComboboxPrimitive.List.Props) {
  return (
    <ComboboxPrimitive.List
      data-slot="combobox-list"
      className={cn(
        "[scrollbar-width:none] [-ms-overflow-style:none] [&::-webkit-scrollbar]:hidden max-h-[min(calc(--spacing(72)---spacing(9)),calc(var(--available-height)---spacing(9)))] scroll-py-1 overflow-y-auto overscroll-contain p-1 data-empty:p-0",
        className,
      )}
      {...props}
    />
  );
}

function ComboboxItem({ className, children, ...props }: ComboboxPrimitive.Item.Props) {
  return (
    <ComboboxPrimitive.Item
      data-slot="combobox-item"
      className={cn(
        "relative flex w-full cursor-default items-center gap-2 rounded-md py-1 pr-8 pl-1.5 text-sm outline-hidden select-none data-highlighted:bg-accent data-highlighted:text-accent-foreground not-data-[variant=destructive]:data-highlighted:**:text-accent-foreground data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
        className,
      )}
      {...props}
    >
      {children}
      <ComboboxPrimitive.ItemIndicator
        render={
          <span className="pointer-events-none absolute right-2 flex size-4 items-center justify-center" />
        }
      >
        <CheckIcon className="pointer-events-none" />
      </ComboboxPrimitive.ItemIndicator>
    </ComboboxPrimitive.Item>
  );
}

function ComboboxGroup({ className, ...props }: ComboboxPrimitive.Group.Props) {
  return (
    <ComboboxPrimitive.Group data-slot="combobox-group" className={cn(className)} {...props} />
  );
}

function ComboboxLabel({ className, ...props }: ComboboxPrimitive.GroupLabel.Props) {
  return (
    <ComboboxPrimitive.GroupLabel
      data-slot="combobox-label"
      className={cn("px-2 py-1.5 text-xs text-muted-foreground", className)}
      {...props}
    />
  );
}

function ComboboxCollection({ ...props }: ComboboxPrimitive.Collection.Props) {
  return <ComboboxPrimitive.Collection data-slot="combobox-collection" {...props} />;
}

function ComboboxEmpty({ className, ...props }: ComboboxPrimitive.Empty.Props) {
  return (
    <ComboboxPrimitive.Empty
      data-slot="combobox-empty"
      className={cn(
        "hidden w-full justify-center py-2 text-center text-sm text-muted-foreground group-data-empty/combobox-content:flex",
        className,
      )}
      {...props}
    />
  );
}

function ComboboxSeparator({ className, ...props }: ComboboxPrimitive.Separator.Props) {
  return (
    <ComboboxPrimitive.Separator
      data-slot="combobox-separator"
      className={cn("-mx-1 my-1 h-px bg-border", className)}
      {...props}
    />
  );
}

function ComboboxChips({
  className,
  ...props
}: React.ComponentPropsWithRef<typeof ComboboxPrimitive.Chips> & ComboboxPrimitive.Chips.Props) {
  return (
    <ComboboxPrimitive.Chips
      data-slot="combobox-chips"
      className={cn(
        "flex min-h-8 flex-wrap items-center gap-1 rounded-lg border border-input bg-transparent bg-clip-padding px-2.5 py-1 text-sm transition-colors focus-within:border-ring focus-within:ring-3 focus-within:ring-ring/50 has-aria-invalid:border-destructive has-aria-invalid:ring-3 has-aria-invalid:ring-destructive/20 has-data-[slot=combobox-chip]:px-1 dark:bg-input/30 dark:has-aria-invalid:border-destructive/50 dark:has-aria-invalid:ring-destructive/40",
        className,
      )}
      {...props}
    />
  );
}

function ComboboxChip({
  className,
  children,
  showRemove = true,
  removeLabel,
  onPointerEnter,
  onPointerLeave,
  render,
  ...props
}: ComboboxPrimitive.Chip.Props & {
  showRemove?: boolean;
  removeLabel?: string;
}) {
  const [isHovered, setIsHovered] = React.useState(false);

  const resolvedRemoveLabel =
    removeLabel ??
    (isString(children) || isNumber(children) ? `Remove ${children}` : "Remove item");

  return (
    <ComboboxPrimitive.Chip
      data-slot="combobox-chip"
      data-hovered={isHovered ? "true" : undefined}
      render={
        render ??
        (({ "aria-readonly": chipAriaReadOnly, ...chipProps }) => (
          <div {...chipProps} data-readonly={chipAriaReadOnly ? "true" : undefined} />
        ))
      }
      onPointerEnter={(event) => {
        onPointerEnter?.(event);

        if (event.pointerType !== "touch") {
          setIsHovered(true);
        }
      }}
      onPointerLeave={(event) => {
        onPointerLeave?.(event);
        setIsHovered(false);
      }}
      className={cn(
        tagVariants({ variant: "default", size: "sm" }),
        "group/combobox-chip",
        className,
      )}
      {...props}
    >
      {children}
      {showRemove && (
        <ComboboxPrimitive.ChipRemove
          aria-label={resolvedRemoveLabel}
          className={tagRemoveVariants({ variant: "default" })}
          data-slot="combobox-chip-remove"
        >
          <XIcon className="pointer-events-none size-3" aria-hidden="true" />
        </ComboboxPrimitive.ChipRemove>
      )}
    </ComboboxPrimitive.Chip>
  );
}

function ComboboxChipsInput({ className, ...props }: ComboboxPrimitive.Input.Props) {
  return (
    <ComboboxPrimitive.Input
      data-slot="combobox-chip-input"
      className={cn("min-w-16 flex-1 outline-none", className)}
      {...props}
    />
  );
}

function useComboboxAnchor() {
  return React.useRef<HTMLDivElement | null>(null);
}

interface ComboboxNormalizedGroup<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> {
  key: string;
  value: string;
  label: React.ReactNode;
  items: Array<NormalizedOption<TValue, TRaw>>;
}

function toComboboxGroups<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(
  entries: ReadonlyArray<NormalizedOptionEntry<TValue, TRaw>>,
): Array<ComboboxNormalizedGroup<TValue, TRaw>> {
  const groups: Array<ComboboxNormalizedGroup<TValue, TRaw>> = [];
  let looseBucket: Array<NormalizedOption<TValue, TRaw>> = [];

  const flushLoose = () => {
    if (looseBucket.length > 0) {
      groups.push({
        key: `group-loose-${groups.length}`,
        value: `group-loose-${groups.length}`,
        label: null,
        items: looseBucket,
      });
      looseBucket = [];
    }
  };

  for (const entry of entries) {
    if (isNormalizedOptionGroup(entry)) {
      flushLoose();
      groups.push({
        key: entry.key,
        value: entry.key,
        label: entry.label,
        items: entry.options,
      });
    } else {
      looseBucket.push(entry);
    }
  }

  flushLoose();

  return groups;
}

export interface ComboboxRenderTagContext<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> {
  option: NormalizedOption<TValue, TRaw>;
  disabled: boolean;
  onRemove: () => void;
}

export type ComboboxOpenChangeEventDetails = Parameters<
  NonNullable<ComboboxPrimitive.Root.Props<string, boolean>["onOpenChange"]>
>[1];

export interface ComboboxCompoundProps<
  Value = string,
  Multiple extends boolean | undefined = false,
  Item = Value,
> extends ComboboxPrimitive.Root.Props<Value, Multiple, Item> {
  options?: never;
  loadOptions?: never;
}

export interface ComboboxShorthandBaseProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> extends Omit<
  ComboboxPrimitive.Root.Props<NormalizedOption<TValue, TRaw>, boolean>,
  | "value"
  | "defaultValue"
  | "onValueChange"
  | "items"
  | "filteredItems"
  | "filter"
  | "isItemEqualToValue"
  | "itemToStringLabel"
  | "itemToStringValue"
  | "children"
  | "multiple"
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
  clearable?: boolean;
  onClear?: () => void;
  clearIcon?: React.ReactNode;
  clearLabel?: string;
  filterOption?: boolean | OptionFilterFn<TValue, TRaw>;
  onSearch?: (query: string) => void;
  searchDebounceMs?: number;
  listAriaLabel?: string;
  id?: string;
  className?: string;
  "aria-label"?: string;
  "aria-labelledby"?: string;
  "aria-describedby"?: string;
  "aria-invalid"?: React.ComponentProps<typeof ComboboxInput>["aria-invalid"];
  onBlur?: React.FocusEventHandler<HTMLInputElement>;
  renderOption?: (option: NormalizedOption<TValue, TRaw>) => React.ReactNode;
  renderPopup?: (menu: React.ReactNode) => React.ReactNode;
  inputProps?: Omit<
    React.ComponentProps<typeof ComboboxInput>,
    "id" | "placeholder" | "clearable" | "onClear" | "clearIcon" | "onBlur"
  >;
  chipsProps?: Omit<React.ComponentProps<typeof ComboboxChips>, "children">;
  contentProps?: Omit<ComboboxContentProps, "children" | "anchor" | "renderPopup">;
}

export interface ComboboxShorthandSingleProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> extends ComboboxShorthandBaseProps<TValue, TRaw> {
  multiple?: false;
  value?: TValue | null;
  defaultValue?: TValue | null;
  onValueChange?: (
    value: TValue | null,
    eventDetails?: ComboboxPrimitive.Root.ChangeEventDetails,
  ) => void;
  maxTagCount?: never;
  renderTag?: never;
  renderMaxTag?: never;
}

export interface ComboboxShorthandMultipleProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> extends ComboboxShorthandBaseProps<TValue, TRaw> {
  multiple: true;
  value?: ReadonlyArray<TValue>;
  defaultValue?: ReadonlyArray<TValue>;
  onValueChange?: (
    value: TValue[],
    eventDetails?: ComboboxPrimitive.Root.ChangeEventDetails,
  ) => void;
  maxTagCount?: number;
  renderTag?: (ctx: ComboboxRenderTagContext<TValue, TRaw>) => React.ReactNode;
  renderMaxTag?: (omittedOptions: Array<NormalizedOption<TValue, TRaw>>) => React.ReactNode;
}

export type ComboboxShorthandProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
> = ComboboxShorthandSingleProps<TValue, TRaw> | ComboboxShorthandMultipleProps<TValue, TRaw>;

export type ComboboxProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
  Value = string,
  Multiple extends boolean | undefined = false,
  Item = Value,
> = ComboboxCompoundProps<Value, Multiple, Item> | ComboboxShorthandProps<TValue, TRaw>;

interface ComboboxImplProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
  Value = string,
  Multiple extends boolean | undefined = false,
  Item = Value,
> extends Omit<
  ComboboxPrimitive.Root.Props<Value, Multiple, Item>,
  | "value"
  | "defaultValue"
  | "onValueChange"
  | "children"
  | "multiple"
  | "items"
  | "filteredItems"
  | "filter"
  | "isItemEqualToValue"
  | "itemToStringLabel"
  | "itemToStringValue"
  | "onItemHighlighted"
> {
  /** Data-driven option list (`string[]`, `{ label, value }[]`, groups, or a Zod enum/literal-union schema). */
  options?: OptionsInput<TValue, TRaw>;
  /** Async option loader supporting initial fetch and debounced remote search. */
  loadOptions?: AsyncOptionsLoader<TValue, TRaw>;
  /** Defer initial `loadOptions` execution until the popup opens. */
  loadOnOpen?: boolean;
  /** Controlled loading state shown inside the combobox popup. */
  loading?: boolean;
  /** Content shown alongside the popup spinner while loading options. */
  loadingText?: React.ReactNode;
  /** Content shown inside the popup when no options match. */
  emptyText?: React.ReactNode;
  /** Maps custom object keys when passing non-standard option records. */
  fieldNames?: OptionFieldNames;
  /** Enables multi-select tag chips inside the input container. */
  multiple?: Multiple | boolean;
  /** Option items array used in compound JSX mode. */
  items?: ComboboxPrimitive.Root.Props<Value, Multiple, Item>["items"];
  /** Pre-filtered items array used in compound JSX mode. */
  filteredItems?: ComboboxPrimitive.Root.Props<Value, Multiple, Item>["filteredItems"];
  /** Custom filter function in compound JSX mode. */
  filter?: ComboboxPrimitive.Root.Props<Value, Multiple, Item>["filter"];
  isItemEqualToValue?:
    | ComboboxPrimitive.Root.Props<Value, Multiple, Item>["isItemEqualToValue"]
    | ComboboxPrimitive.Root.Props<NormalizedOption<TValue, TRaw>, boolean>["isItemEqualToValue"];
  itemToStringLabel?:
    | ComboboxPrimitive.Root.Props<Value, Multiple, Item>["itemToStringLabel"]
    | ComboboxPrimitive.Root.Props<NormalizedOption<TValue, TRaw>, boolean>["itemToStringLabel"];
  itemToStringValue?:
    | ComboboxPrimitive.Root.Props<Value, Multiple, Item>["itemToStringValue"]
    | ComboboxPrimitive.Root.Props<NormalizedOption<TValue, TRaw>, boolean>["itemToStringValue"];
  onItemHighlighted?:
    | ComboboxPrimitive.Root.Props<Value, Multiple, Item>["onItemHighlighted"]
    | ComboboxPrimitive.Root.Props<NormalizedOption<TValue, TRaw>, boolean>["onItemHighlighted"];
  /** Controlled selected value (or array of values when `multiple` is `true`). */
  value?:
    | TValue
    | ReadonlyArray<TValue>
    | ComboboxPrimitive.Root.Props<Value, Multiple, Item>["value"]
    | null;
  /** Uncontrolled initial selected value (or array of values when `multiple` is `true`). */
  defaultValue?:
    | TValue
    | ReadonlyArray<TValue>
    | ComboboxPrimitive.Root.Props<Value, Multiple, Item>["defaultValue"]
    | null;
  /** Callback fired when the selected value or values change. */
  onValueChange?:
    | ((value: TValue | null, eventDetails?: ComboboxPrimitive.Root.ChangeEventDetails) => void)
    | ((value: TValue[], eventDetails?: ComboboxPrimitive.Root.ChangeEventDetails) => void)
    | ComboboxPrimitive.Root.Props<Value, Multiple, Item>["onValueChange"];
  /** Placeholder text displayed when input is empty. */
  placeholder?: string;
  /** Shows a clear button inside the combobox when a selection or query is present. */
  clearable?: boolean;
  /** Callback fired when the selection is cleared via the clear button. */
  onClear?: () => void;
  /** Custom icon rendered inside the clear button. */
  clearIcon?: React.ReactNode;
  /** Accessible label for the clear button. */
  clearLabel?: string;
  /** Client-side filter toggle or custom predicate applied on input query changes. */
  filterOption?: boolean | OptionFilterFn<TValue, TRaw>;
  /** Callback fired when the user types in the combobox search input. */
  onSearch?: (query: string) => void;
  /** Debounce duration (ms) for async `loadOptions` requests. */
  searchDebounceMs?: number;
  /** Accessible label applied to the popup listbox. */
  listAriaLabel?: string;
  /** Maximum number of selected tags rendered before collapsing extras into `+N`. */
  maxTagCount?: number;
  /** Custom renderer for each option item in the popup list. */
  renderOption?: (option: NormalizedOption<TValue, TRaw>) => React.ReactNode;
  /** Custom renderer for each selected tag chip in `multiple` mode. */
  renderTag?: (ctx: ComboboxRenderTagContext<TValue, TRaw>) => React.ReactNode;
  /** Custom renderer for the `+N` overflow tag when exceeding `maxTagCount`. */
  renderMaxTag?: (omittedOptions: Array<NormalizedOption<TValue, TRaw>>) => React.ReactNode;
  /** Wraps or decorates the popup option menu container. */
  renderPopup?: (menu: React.ReactNode) => React.ReactNode;
  /** Disables interaction on the combobox input and options. */
  disabled?: boolean;
  /** Marks the combobox input and chips read-only. */
  readOnly?: boolean;
  /** Custom CSS class name applied to the input or chips container. */
  className?: string;
  /** Compound `<ComboboxInput>`, `<ComboboxChips>`, and `<ComboboxContent>` children. */
  children?: React.ReactNode;
}

function isComboboxShorthandProps<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
  Value = string,
  Multiple extends boolean | undefined = false,
  Item = Value,
>(
  props: ComboboxImplProps<TValue, TRaw, Value, Multiple, Item>,
): props is ComboboxShorthandProps<TValue, TRaw> {
  return (
    props.children === undefined && (props.options !== undefined || props.loadOptions !== undefined)
  );
}

function ComboboxShorthand<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
>(props: ComboboxShorthandProps<TValue, TRaw>) {
  const {
    options,
    loadOptions,
    loadOnOpen = false,
    loading,
    loadingText = "Loading...",
    emptyText = "No matching options",
    fieldNames,
    placeholder,
    clearable = false,
    onClear,
    clearIcon,
    clearLabel = "Clear selection",
    filterOption,
    onSearch,
    searchDebounceMs,
    listAriaLabel,
    id,
    className,
    "aria-label": ariaLabel,
    "aria-labelledby": ariaLabelledBy,
    "aria-describedby": ariaDescribedBy,
    "aria-invalid": ariaInvalid,
    onBlur,
    renderOption,
    renderPopup,
    inputProps,
    chipsProps,
    contentProps,
    disabled,
    readOnly,
    open,
    defaultOpen,
    onOpenChange,
    onInputValueChange,
    multiple,
    value,
    defaultValue,
    onValueChange: _onValueChange,
    maxTagCount,
    renderTag,
    renderMaxTag,
    ...rootRest
  } = props;

  const anchor = useComboboxAnchor();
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

  const resolveOptionByKey = React.useCallback(
    (key: string): NormalizedOption<TValue, TRaw> => {
      const existing = optionByKey.get(key);

      if (existing) {
        return existing;
      }

      return {
        key,
        label: key,
        textLabel: key,
        // SAFETY: Unmatched key falls back to `TValue` until options resolve.
        value: key as TValue,
        disabled: false,
        raw: undefined,
      };
    },
    [optionByKey],
  );

  const activeSingleKey = !isMultiple
    ? isControlled
      ? !Array.isArray(value)
        ? encodeOptionKey(value, optionByValue)
        : null
      : uncontrolledSingleKey
    : null;

  const selectedSingleOption = React.useMemo(
    () => (activeSingleKey !== null ? resolveOptionByKey(activeSingleKey) : null),
    [activeSingleKey, resolveOptionByKey],
  );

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

  const selectedMultiOptions = React.useMemo(
    () => activeMultiKeys.map(resolveOptionByKey),
    [activeMultiKeys, resolveOptionByKey],
  );

  const hasGroups = React.useMemo(() => entries.some(isNormalizedOptionGroup), [entries]);

  const groupedItems = React.useMemo(
    () => (hasGroups ? toComboboxGroups(entries) : undefined),
    [hasGroups, entries],
  );

  const handleOpenChange = (nextOpen: boolean, eventDetails: ComboboxOpenChangeEventDetails) => {
    if (open === undefined) {
      setIsOpen(nextOpen);
    }

    if (!nextOpen && searchQuery) {
      setSearchQuery("");
      onSearch?.("");
    }

    onOpenChange?.(nextOpen, eventDetails);
  };

  const handleInputValueChange = (
    nextInputValue: string,
    eventDetails: ComboboxPrimitive.Root.ChangeEventDetails,
  ) => {
    const isUserTyping =
      eventDetails.reason === "input-change" ||
      (eventDetails.reason === "input-clear" && !eventDetails.isItemPress) ||
      eventDetails.reason === "clear-press";

    if (isUserTyping) {
      setSearchQuery(nextInputValue);
      onSearch?.(nextInputValue);
    }

    onInputValueChange?.(nextInputValue, eventDetails);
  };

  const renderComboboxItem = (opt: NormalizedOption<TValue, TRaw>) => (
    <ComboboxItem key={opt.key} value={opt} disabled={opt.disabled}>
      {renderOption ? renderOption(opt) : opt.label}
    </ComboboxItem>
  );

  const contentNode = (
    <ComboboxContent
      anchor={isMultiple ? anchor : undefined}
      renderPopup={renderPopup}
      {...contentProps}
    >
      {isLoading && (
        <div
          data-slot="combobox-loading"
          role="status"
          className={cn(
            "flex items-center gap-2 text-muted-foreground",
            flatOptions.length === 0
              ? "w-full justify-center px-2 py-3 text-sm"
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
      {!isLoading && <ComboboxEmpty>{emptyText}</ComboboxEmpty>}
      <ComboboxList
        aria-label={listAriaLabel ?? ariaLabel ?? "Options"}
        className={cn(isLoading && "opacity-60 transition-opacity")}
      >
        {groupedItems
          ? (group: ComboboxNormalizedGroup<TValue, TRaw>, index: number) => (
              <ComboboxGroup key={group.key} items={group.items}>
                {group.label !== null && group.label !== undefined && (
                  <ComboboxLabel>{group.label}</ComboboxLabel>
                )}
                <ComboboxCollection>{renderComboboxItem}</ComboboxCollection>
                {index < groupedItems.length - 1 && <ComboboxSeparator />}
              </ComboboxGroup>
            )
          : renderComboboxItem}
      </ComboboxList>
    </ComboboxContent>
  );

  if (props.multiple) {
    const multiProps = props;

    const handleMultiClear = () => {
      if (!isControlled) {
        setUncontrolledMultiKeys([]);
      }

      onClear?.();
    };

    const removeOptionByKey = (targetKey: string) => {
      const nextKeys = activeMultiKeys.filter((k) => k !== targetKey);

      if (!isControlled) {
        setUncontrolledMultiKeys(nextKeys);
      }

      multiProps.onValueChange?.(nextKeys.map((k) => decodeOptionKey(k, optionByKey)));
    };

    return (
      <ComboboxRoot<NormalizedOption<TValue, TRaw>, true>
        {...rootRest}
        multiple
        items={groupedItems ?? flatOptions}
        filter={null}
        disabled={disabled}
        readOnly={readOnly}
        open={open}
        defaultOpen={defaultOpen}
        onOpenChange={handleOpenChange}
        onInputValueChange={handleInputValueChange}
        value={selectedMultiOptions}
        isItemEqualToValue={(a, b) => a.key === b.key}
        itemToStringLabel={(item) => item.textLabel}
        itemToStringValue={(item) => item.key}
        onValueChange={(nextOptions, eventDetails) => {
          const nextKeys = nextOptions.map((item) => item.key);

          if (!isControlled) {
            setUncontrolledMultiKeys(nextKeys);
          }

          multiProps.onValueChange?.(
            nextOptions.map((item) => item.value),
            eventDetails,
          );
        }}
      >
        <ComboboxChips
          ref={anchor}
          aria-invalid={ariaInvalid}
          {...chipsProps}
          className={cn("w-full", className, chipsProps?.className)}
        >
          <ComboboxValue>
            {(currentItems: Array<NormalizedOption<TValue, TRaw>>) => {
              const hasMax = maxTagCount !== undefined && maxTagCount >= 0;
              const visibleItems = hasMax ? currentItems.slice(0, maxTagCount) : currentItems;
              const omittedItems = hasMax ? currentItems.slice(maxTagCount) : [];

              return (
                <>
                  {visibleItems.map((opt) =>
                    renderTag ? (
                      <React.Fragment key={opt.key}>
                        {renderTag({
                          option: opt,
                          disabled: Boolean(disabled || opt.disabled),
                          onRemove: () => removeOptionByKey(opt.key),
                        })}
                      </React.Fragment>
                    ) : (
                      <ComboboxChip
                        key={opt.key}
                        showRemove={!disabled && !readOnly && !opt.disabled}
                        removeLabel={`Remove ${opt.textLabel}`}
                      >
                        {opt.label}
                      </ComboboxChip>
                    ),
                  )}
                  {omittedItems.length > 0 && (
                    <Tag
                      data-slot="combobox-tag-overflow"
                      size="sm"
                      variant="default"
                      removable={false}
                      className="bg-muted/70 text-muted-foreground"
                    >
                      {renderMaxTag ? renderMaxTag(omittedItems) : `+${omittedItems.length}`}
                    </Tag>
                  )}
                  <ComboboxChipsInput
                    id={id}
                    aria-label={ariaLabel}
                    aria-labelledby={ariaLabelledBy}
                    aria-describedby={ariaDescribedBy}
                    placeholder={currentItems.length === 0 ? placeholder : ""}
                    onBlur={onBlur}
                  />
                  {clearable && currentItems.length > 0 && !disabled && !readOnly && (
                    <ComboboxClear
                      ariaLabel={clearLabel}
                      clearIcon={clearIcon}
                      onClear={handleMultiClear}
                      className="ml-auto shrink-0"
                    />
                  )}
                </>
              );
            }}
          </ComboboxValue>
        </ComboboxChips>
        {contentNode}
      </ComboboxRoot>
    );
  }

  const singleProps = props;

  return (
    <ComboboxRoot<NormalizedOption<TValue, TRaw>, false>
      {...rootRest}
      items={groupedItems ?? flatOptions}
      filter={null}
      disabled={disabled}
      readOnly={readOnly}
      open={open}
      defaultOpen={defaultOpen}
      onOpenChange={handleOpenChange}
      onInputValueChange={handleInputValueChange}
      value={selectedSingleOption}
      isItemEqualToValue={(a, b) => a.key === b.key}
      itemToStringLabel={(item) => item.textLabel}
      itemToStringValue={(item) => item.key}
      onValueChange={(nextOption, eventDetails) => {
        if (!isControlled) {
          setUncontrolledSingleKey(nextOption ? nextOption.key : null);
        }

        singleProps.onValueChange?.(nextOption ? nextOption.value : null, eventDetails);
      }}
    >
      <ComboboxInput
        id={id}
        placeholder={placeholder}
        clearable={clearable}
        onClear={() => {
          if (!isControlled) {
            setUncontrolledSingleKey(null);
          }

          onClear?.();
        }}
        clearIcon={clearIcon}
        disabled={disabled}
        readOnly={readOnly}
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        aria-describedby={ariaDescribedBy}
        aria-invalid={ariaInvalid}
        onBlur={onBlur}
        {...inputProps}
        className={cn("w-full", className, inputProps?.className)}
      />
      {contentNode}
    </ComboboxRoot>
  );
}

function Combobox<TValue extends OptionPrimitive = OptionPrimitive, TRaw = OptionItem<TValue>>(
  props: ComboboxShorthandSingleProps<TValue, TRaw>,
): React.JSX.Element;
function Combobox<TValue extends OptionPrimitive = OptionPrimitive, TRaw = OptionItem<TValue>>(
  props: ComboboxShorthandMultipleProps<TValue, TRaw>,
): React.JSX.Element;
function Combobox<Value = string, Multiple extends boolean | undefined = false, Item = Value>(
  props: ComboboxCompoundProps<Value, Multiple, Item>,
): React.JSX.Element;
function Combobox<
  TValue extends OptionPrimitive = OptionPrimitive,
  TRaw = OptionItem<TValue>,
  Value = string,
  Multiple extends boolean | undefined = false,
  Item = Value,
>(props: ComboboxImplProps<TValue, TRaw, Value, Multiple, Item>): React.JSX.Element {
  if (isComboboxShorthandProps(props)) {
    return <ComboboxShorthand {...props} />;
  }

  // SAFETY: Function overloads ensure `props` is `ComboboxCompoundProps` when shorthand condition is false.
  return <ComboboxRoot {...(props as ComboboxCompoundProps<Value, Multiple, Item>)} />;
}

export {
  Combobox,
  ComboboxChip,
  ComboboxChips,
  ComboboxChipsInput,
  ComboboxCollection,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxGroup,
  ComboboxInput,
  ComboboxItem,
  ComboboxLabel,
  ComboboxList,
  ComboboxSeparator,
  ComboboxTrigger,
  ComboboxValue,
  useComboboxAnchor,
};
