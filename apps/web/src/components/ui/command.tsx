"use client";

import * as React from "react";
import { SearchIcon } from "@animateicons/react/lucide";
import { Command as CommandPrimitive } from "cmdk";
import { CheckIcon } from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { InputGroup, InputGroupAddon } from "@/components/ui/input-group";
import {
  useAnimatedIcon,
  type AnimatedIconProps,
  type UseAnimatedIconOptions,
} from "@/hooks/use-animated-icon";
import { cn, isBoolean, isFunction } from "@/lib/utils";

/** Static icon node or render function receiving `useAnimatedIcon` `iconProps`. */
export type CommandIcon = React.ReactNode | ((iconProps: AnimatedIconProps) => React.ReactNode);

/** Configures `@animateicons/react` playback (`initial`, `hover`, `click`, `enabled`, `animating`) or `false` to disable. */
export type CommandIconAnimation = boolean | UseAnimatedIconOptions;

export interface CommandProps extends React.ComponentProps<typeof CommandPrimitive> {
  /** Accessible label for the command menu (not shown visibly). */
  label?: string;
  /** Whether `cmdk` automatically filters and sorts items based on the search query (default: `true`). */
  shouldFilter?: boolean;
  /** Custom filter scoring function returning a match score between `0` (hidden) and `1`. */
  filter?: React.ComponentProps<typeof CommandPrimitive>["filter"];
  /** Uncontrolled initial selected item value. */
  defaultValue?: string;
  /** Controlled selected item value. */
  value?: string;
  /** Callback invoked when the highlighted/selected item value changes. */
  onValueChange?: (value: string) => void;
  /** Whether arrow-key navigation wraps around at the start and end of the list (default: `false`). */
  loop?: boolean;
  /** Disables changing selection via pointer move events (default: `false`). */
  disablePointerSelection?: boolean;
  /** Enables Ctrl+N/J/P/K vim-style navigation shortcuts (default: `true`). */
  vimBindings?: boolean;
}

export interface CommandDialogProps extends Omit<React.ComponentProps<typeof Dialog>, "children"> {
  /** Accessible dialog title announced to screen readers (default: `"Command Palette"`). */
  title?: string;
  /** Accessible dialog description announced to screen readers (default: `"Search for a command to run..."`). */
  description?: string;
  /** Additional CSS classes applied to `DialogContent`. */
  className?: string;
  /** Whether to render the top-right dialog close button (default: `false`). */
  showCloseButton?: boolean;
  /** Command palette content rendered inside the dialog. */
  children: React.ReactNode;
}

export interface CommandInputProps extends React.ComponentProps<typeof CommandPrimitive.Input> {
  /**
   * Leading icon inside the search input addon:
   * - `undefined`: renders the default animated `SearchIcon`
   * - `(iconProps) => ReactNode`: renders a custom `@animateicons/react` icon synced with viewport entry & hover
   * - `ReactNode`: renders a custom static icon
   * - `null` or `false`: hides the leading icon addon
   */
  icon?: CommandIcon | null;
  /** Configures `@animateicons/react` playback for the leading icon (defaults to `{ initial: true, hover: true }`), or `false` to disable. */
  iconAnimation?: CommandIconAnimation;
  /** Placeholder text displayed when the search input is empty. */
  placeholder?: string;
  /** Controlled search query string. */
  value?: string;
  /** Callback invoked when the search input value changes. */
  onValueChange?: (search: string) => void;
  /** Disables the search input and suppresses icon animation. */
  disabled?: boolean;
}

export interface CommandListProps extends React.ComponentProps<typeof CommandPrimitive.List> {
  /** Accessible label for the listbox of suggestions. */
  label?: string;
}

export interface CommandEmptyProps extends React.ComponentProps<typeof CommandPrimitive.Empty> {}

export interface CommandGroupProps extends React.ComponentProps<typeof CommandPrimitive.Group> {
  /** Optional heading displayed above this group of command items. */
  heading?: React.ReactNode;
  /** Unique identifier for this group when `heading` is omitted. */
  value?: string;
  /** Keeps this group mounted regardless of current search filtering. */
  forceMount?: boolean;
}

export interface CommandSeparatorProps extends React.ComponentProps<
  typeof CommandPrimitive.Separator
> {
  /** Keeps the separator visible even while a search query is active. */
  alwaysRender?: boolean;
}

export interface CommandItemProps extends React.ComponentProps<typeof CommandPrimitive.Item> {
  /** Leading static icon node or render function receiving `useAnimatedIcon` `iconProps`. */
  icon?: CommandIcon;
  /** Configures `@animateicons/react` playback when `icon` is a render function (defaults to `{ initial: true, hover: true }`), or `false` to disable. */
  iconAnimation?: CommandIconAnimation;
  /** Unique item value used for selection and filtering (defaults to inferred text content). */
  value?: string;
  /** Additional search keywords matched against the query alongside `value`. */
  keywords?: string[];
  /** Disables item interaction and suppresses icon animation. */
  disabled?: boolean;
  /** Callback invoked when the item is activated via click or keyboard Enter. */
  onSelect?: (value: string) => void;
  /** Keeps this item mounted regardless of current search filtering. */
  forceMount?: boolean;
}

export interface CommandShortcutProps extends React.ComponentProps<"span"> {}

function resolveCommandIconAnimation(
  config: CommandIconAnimation | undefined,
  disabled: boolean,
): UseAnimatedIconOptions {
  if (config === false) {
    return { initial: false, hover: false, click: false, enabled: false };
  }

  if (config === undefined || isBoolean(config)) {
    return {
      initial: true,
      hover: true,
      click: false,
      enabled: !disabled,
    };
  }

  return {
    initial: true,
    hover: true,
    click: false,
    ...config,
    enabled: (config.enabled ?? true) && !disabled,
  };
}

function resolveCommandIconNode(
  icon: CommandIcon | undefined,
  iconProps: AnimatedIconProps,
): React.ReactNode {
  if (isFunction(icon)) {
    return icon(iconProps);
  }

  return icon;
}

/** Root composable command palette container powered by `cmdk`. */
function Command({ className, ...props }: CommandProps): React.JSX.Element {
  return (
    <CommandPrimitive
      data-slot="command"
      className={cn(
        "flex size-full flex-col overflow-hidden rounded-xl! bg-popover p-1 text-popover-foreground",
        className,
      )}
      {...props}
    />
  );
}

/** Modal dialog wrapper hosting a `Command` palette with screen-reader title and description. */
function CommandDialog({
  title = "Command Palette",
  description = "Search for a command to run...",
  children,
  className,
  showCloseButton = false,
  ...props
}: CommandDialogProps): React.JSX.Element {
  return (
    <Dialog {...props}>
      <DialogHeader className="sr-only">
        <DialogTitle>{title}</DialogTitle>
        <DialogDescription>{description}</DialogDescription>
      </DialogHeader>
      <DialogContent
        className={cn("top-1/3 translate-y-0 overflow-hidden rounded-xl! p-0", className)}
        showCloseButton={showCloseButton}
      >
        {children}
      </DialogContent>
    </Dialog>
  );
}

/** Search input row for `Command` supporting customizable static or hover/initial animated leading icons. */
function CommandInput({
  className,
  disabled,
  icon,
  iconAnimation,
  ...props
}: CommandInputProps): React.JSX.Element {
  const isDefaultIcon = icon === undefined;
  const isHiddenIcon = icon === null || icon === false;
  const hasAnimatedIcon = isDefaultIcon || isFunction(icon);
  const animOptions = resolveCommandIconAnimation(iconAnimation, Boolean(disabled));

  const iconAnim = useAnimatedIcon({
    ...animOptions,
    enabled: hasAnimatedIcon && animOptions.enabled !== false,
  });

  const iconNode = isHiddenIcon ? null : isDefaultIcon ? (
    <SearchIcon {...iconAnim.iconProps} size={16} className="size-4 shrink-0 opacity-50" />
  ) : (
    resolveCommandIconNode(icon, iconAnim.iconProps)
  );

  return (
    <div data-slot="command-input-wrapper" className="p-1 pb-0">
      <InputGroup
        className="h-8! rounded-lg! border-input/30 bg-input/30 shadow-none! *:data-[slot=input-group-addon]:pl-2!"
        {...(hasAnimatedIcon ? iconAnim.triggerProps : undefined)}
      >
        <CommandPrimitive.Input
          data-slot="command-input"
          disabled={disabled}
          className={cn(
            "w-full text-sm outline-hidden disabled:cursor-not-allowed disabled:opacity-50",
            className,
          )}
          {...props}
        />
        {!isHiddenIcon && (
          <InputGroupAddon className="[&_svg:not([class*='size-'])]:size-4 [&_[data-slot=animated-icon]]:shrink-0">
            {iconNode}
          </InputGroupAddon>
        )}
      </InputGroup>
    </div>
  );
}

/** Scrollable container holding filtered `CommandGroup`, `CommandItem`, and `CommandEmpty` nodes. */
function CommandList({ className, ...props }: CommandListProps): React.JSX.Element {
  return (
    <CommandPrimitive.List
      data-slot="command-list"
      className={cn(
        "[scrollbar-width:none] [-ms-overflow-style:none] [&::-webkit-scrollbar]:hidden max-h-72 scroll-py-1 overflow-x-hidden overflow-y-auto outline-none",
        className,
      )}
      {...props}
    />
  );
}

/** Empty-state placeholder shown automatically when no `CommandItem` matches the active query. */
function CommandEmpty({ className, ...props }: CommandEmptyProps): React.JSX.Element {
  return (
    <CommandPrimitive.Empty
      data-slot="command-empty"
      className={cn("py-6 text-center text-sm", className)}
      {...props}
    />
  );
}

/** Labeled section grouping related `CommandItem` entries. */
function CommandGroup({ className, ...props }: CommandGroupProps): React.JSX.Element {
  return (
    <CommandPrimitive.Group
      data-slot="command-group"
      className={cn(
        "overflow-hidden p-1 text-foreground **:[[cmdk-group-heading]]:px-2 **:[[cmdk-group-heading]]:py-1.5 **:[[cmdk-group-heading]]:text-xs **:[[cmdk-group-heading]]:font-medium **:[[cmdk-group-heading]]:text-muted-foreground",
        className,
      )}
      {...props}
    />
  );
}

/** Visual divider between `CommandGroup` sections that hides automatically while searching unless `alwaysRender` is set. */
function CommandSeparator({ className, ...props }: CommandSeparatorProps): React.JSX.Element {
  return (
    <CommandPrimitive.Separator
      data-slot="command-separator"
      className={cn("-mx-1 h-px bg-border", className)}
      {...props}
    />
  );
}

/** Selectable command option supporting customizable static or hover/initial animated icons via `icon` and `iconAnimation`. */
function CommandItem({
  ref,
  className,
  children,
  disabled,
  icon,
  iconAnimation,
  onMouseEnter,
  onMouseLeave,
  onSelect,
  ...props
}: CommandItemProps): React.JSX.Element {
  const hasAnimatedIcon = isFunction(icon);
  const animOptions = resolveCommandIconAnimation(iconAnimation, Boolean(disabled));

  const shouldTriggerOnSelect = Boolean(
    hasAnimatedIcon && animOptions.click && animOptions.enabled !== false,
  );

  // `cmdk` overrides `onClick` on `CommandPrimitive.Item`, so keep `click` disabled here and fire on `onSelect` if requested.
  const iconAnim = useAnimatedIcon({
    ...animOptions,
    click: false,
    enabled: hasAnimatedIcon && animOptions.enabled !== false,
  });

  const iconNode = resolveCommandIconNode(icon, iconAnim.iconProps);

  const triggerProps = hasAnimatedIcon
    ? iconAnim.getTriggerProps<HTMLDivElement>({
        ref,
        onMouseEnter,
        onMouseLeave,
      })
    : {
        ...(ref !== undefined ? { ref } : undefined),
        ...(onMouseEnter ? { onMouseEnter } : undefined),
        ...(onMouseLeave ? { onMouseLeave } : undefined),
      };

  const handleSelect =
    onSelect || shouldTriggerOnSelect
      ? (selectedValue: string) => {
          if (shouldTriggerOnSelect) {
            iconAnim.start();
          }

          onSelect?.(selectedValue);
        }
      : undefined;

  return (
    <CommandPrimitive.Item
      data-slot="command-item"
      disabled={disabled}
      className={cn(
        "group/command-item relative flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-hidden select-none in-data-[slot=dialog-content]:rounded-lg! data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50 data-selected:bg-muted data-selected:text-foreground [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4 [&_[data-slot=animated-icon]]:pointer-events-none [&_[data-slot=animated-icon]]:shrink-0 data-selected:*:[svg]:text-foreground data-selected:[&_[data-slot=animated-icon]]:text-foreground",
        className,
      )}
      {...props}
      {...triggerProps}
      onSelect={handleSelect}
    >
      {iconNode}
      {children}
      <CheckIcon className="ml-auto opacity-0 group-has-data-[slot=command-shortcut]/command-item:hidden group-data-[checked=true]/command-item:opacity-100" />
    </CommandPrimitive.Item>
  );
}

/** Right-aligned keyboard shortcut hint rendered inside a `CommandItem`. */
function CommandShortcut({ className, ...props }: CommandShortcutProps): React.JSX.Element {
  return (
    <span
      data-slot="command-shortcut"
      className={cn(
        "ml-auto text-xs tracking-widest text-muted-foreground group-data-selected/command-item:text-foreground",
        className,
      )}
      {...props}
    />
  );
}

export {
  Command,
  CommandDialog,
  CommandInput,
  CommandList,
  CommandEmpty,
  CommandGroup,
  CommandItem,
  CommandShortcut,
  CommandSeparator,
};
