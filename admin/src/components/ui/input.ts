import { Input as FoldkitInput } from "@foldkit/ui";
import type { Html, HtmlBuilder } from "foldkit/html";

import { cn } from "@/lib/utils";

// jfa.dev's sizes and focus ring, as in native-select.ts.
export const inputClass =
  "ui-input dark:bg-input/30 border-input focus-visible:border-ring focus-visible:ring-ring/30 aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40 aria-invalid:border-destructive dark:aria-invalid:border-destructive/50 h-7 rounded-md border bg-transparent px-2 py-0.5 transition-colors focus-visible:ring-2 aria-invalid:ring-2 w-full min-w-0 outline-none placeholder:text-muted-foreground disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50";

export const inputLabelClass = "type-label text-muted-foreground";

export const inputDescriptionClass = "text-sm text-muted-foreground";

export const inputWrapperClass = "group/field flex flex-col gap-1.5 w-full";

export type InputConfig<M> = Readonly<{
  id: string;
  label: string;
  description?: string;
  onInput?: (value: string) => M;
  value?: string;
  isDisabled?: boolean;
  isReadOnly?: boolean;
  isInvalid?: boolean;
  isAutofocus?: boolean;
  name?: string;
  type?: string;
  placeholder?: string;
  className?: string;
  labelClass?: string;
  descriptionClass?: string;
  wrapperClass?: string;
}>;

/** Styled text input with label and optional description, built on the
 *  @foldkit/ui Input helper. */
export const input = <M>(config: InputConfig<M>, h: HtmlBuilder<M>): Html =>
  FoldkitInput.view<M>(
    {
      id: config.id,
      hasDescription: config.description !== undefined,
      onInput: config.onInput,
      value: config.value,
      isDisabled: config.isDisabled,
      isReadOnly: config.isReadOnly,
      isInvalid: config.isInvalid,
      isAutofocus: config.isAutofocus,
      name: config.name,
      type: config.type,
      placeholder: config.placeholder,
      toView: (attributes) =>
        h.div(
          [
            h.Class(cn(inputWrapperClass, config.wrapperClass)),
            ...(config.isDisabled ? [h.DataAttribute("disabled", "")] : []),
          ],
          [
            h.label(
              [
                ...attributes.label,
                h.DataAttribute("slot", "label"),
                h.Class(cn(inputLabelClass, config.labelClass)),
              ],
              [config.label],
            ),
            h.input([
              ...attributes.input,
              h.DataAttribute("slot", "input"),
              h.Class(cn(inputClass, config.className)),
            ]),
            config.description === undefined
              ? h.empty
              : h.span(
                  [
                    ...attributes.description,
                    h.Class(cn(inputDescriptionClass, config.descriptionClass)),
                  ],
                  [config.description],
                ),
          ],
        ),
    },
    h,
  );
