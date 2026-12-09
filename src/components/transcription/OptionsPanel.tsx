import { useId, useMemo } from "react";
import { msg } from "@lingui/core/macro";
import { useLingui } from "@lingui/react";
import { Trans } from "@lingui/react/macro";
import { SlidersHorizontalIcon } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Field,
  FieldContent,
  FieldDescription,
  FieldGroup,
  FieldLabel,
  FieldLegend,
  FieldSet,
  FieldTitle,
} from "@/components/ui/field";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from "@/components/ui/sheet";
import { Switch } from "@/components/ui/switch";
import { localizeLanguageGroups } from "@/lib/app-constants";
import type { OptionsState } from "@/types/transcription";

export function OptionsPanel({
  options,
  onChange,
}: {
  options: OptionsState;
  onChange: (next: OptionsState) => void;
}) {
  const { _ } = useLingui();
  const outputId = useId();
  const segmentId = useId();
  const languageGroups = useMemo(() => localizeLanguageGroups(_), [_]);
  const languageItems = useMemo(
    () => languageGroups.flatMap((group) => group.items),
    [languageGroups],
  );
  const language = languageItems.find(
    (item) => item.value === options.language,
  );
  const outputFormats = [
    options.writeTxt ? "TXT" : null,
    options.writeSrt ? "SRT" : null,
    options.writeJson ? "JSON" : null,
  ].filter(Boolean);
  const summaryItems = [
    language?.label ?? _(msg`Auto-detect`),
    outputFormats.length > 0
      ? `${_(msg`Output`)} ${outputFormats.join("、")}`
      : _(msg`No file output`),
    options.segmentByPunctuation
      ? _(msg`Split by punctuation`)
      : _(msg`Split by audio segments`),
  ].filter(Boolean);

  return (
    <Sheet>
      <div className="flex min-w-0 items-center justify-between gap-3 rounded-lg border bg-muted/40 px-3 py-2.5">
        <div className="min-w-0">
          <div className="text-sm font-medium">
            <Trans>Transcription settings</Trans>
          </div>
          <div className="truncate text-sm text-muted-foreground">
            {summaryItems.join(" · ")}
          </div>
        </div>
        <SheetTrigger render={<Button variant="outline" size="sm" />}>
          <SlidersHorizontalIcon data-icon="inline-start" />
          <Trans>Adjust</Trans>
        </SheetTrigger>
      </div>
      <SheetContent className="w-[min(420px,100vw)]">
        <SheetHeader>
          <SheetTitle>
            <Trans>Transcription settings</Trans>
          </SheetTitle>
          <SheetDescription>
            <Trans>
              Usually keep automatic detection; change this only when you need a
              specific language or output format.
            </Trans>
          </SheetDescription>
        </SheetHeader>
        <div className="min-h-0 scroll-fade overflow-auto px-4 pb-4">
          <FieldGroup>
            <Field>
              <FieldLabel>
                <Trans>Output language</Trans>
              </FieldLabel>
              <Select
                items={languageItems}
                value={options.language}
                onValueChange={(value) =>
                  onChange({ ...options, language: String(value) })
                }
              >
                <SelectTrigger
                  className="w-full"
                  aria-label={_(msg`Output language`)}
                >
                  <SelectValue>
                    {language?.label ?? <Trans>Auto-detect</Trans>}
                  </SelectValue>
                </SelectTrigger>
                <SelectContent alignItemWithTrigger={false}>
                  <SelectGroup>
                    {languageGroups.map((group) => (
                      <SelectGroup key={group.id}>
                        <SelectLabel>{group.label}</SelectLabel>
                        {group.items.map((item) => (
                          <SelectItem key={item.value} value={item.value}>
                            {item.label}
                          </SelectItem>
                        ))}
                      </SelectGroup>
                    ))}
                  </SelectGroup>
                </SelectContent>
              </Select>
            </Field>

            <FieldSet>
              <FieldLegend variant="label">
                <Trans>Output formats</Trans>
              </FieldLegend>
              <FieldDescription>
                <Trans>Export multiple formats to the selected folder.</Trans>
              </FieldDescription>
              <FieldGroup className="gap-3">
                <Field orientation="horizontal">
                  <FieldLabel htmlFor={`${outputId}-txt`}>
                    <FieldContent>
                      <FieldTitle>
                        <Trans>TXT text</Trans>
                      </FieldTitle>
                      <FieldDescription id={`${outputId}-txt-description`}>
                        <Trans>Export a plain-text transcript.</Trans>
                      </FieldDescription>
                    </FieldContent>
                  </FieldLabel>
                  <Checkbox
                    id={`${outputId}-txt`}
                    aria-describedby={`${outputId}-txt-description`}
                    checked={options.writeTxt}
                    onCheckedChange={(checked) =>
                      onChange({ ...options, writeTxt: checked === true })
                    }
                  />
                </Field>
                <Field orientation="horizontal">
                  <FieldLabel htmlFor={`${outputId}-srt`}>
                    <FieldContent>
                      <FieldTitle>
                        <Trans>SRT subtitles</Trans>
                      </FieldTitle>
                      <FieldDescription id={`${outputId}-srt-description`}>
                        <Trans>
                          Create subtitles synchronized with the audio.
                        </Trans>
                      </FieldDescription>
                    </FieldContent>
                  </FieldLabel>
                  <Checkbox
                    id={`${outputId}-srt`}
                    aria-describedby={`${outputId}-srt-description`}
                    checked={options.writeSrt}
                    onCheckedChange={(checked) =>
                      onChange({ ...options, writeSrt: checked === true })
                    }
                  />
                </Field>
                <Field orientation="horizontal">
                  <FieldLabel htmlFor={`${outputId}-json`}>
                    <FieldContent>
                      <FieldTitle>
                        <Trans>JSON data</Trans>
                      </FieldTitle>
                      <FieldDescription id={`${outputId}-json-description`}>
                        <Trans>
                          Output segmented data; supported languages include
                          word-level timestamps.
                        </Trans>
                      </FieldDescription>
                    </FieldContent>
                  </FieldLabel>
                  <Checkbox
                    id={`${outputId}-json`}
                    aria-describedby={`${outputId}-json-description`}
                    checked={options.writeJson}
                    onCheckedChange={(checked) =>
                      onChange({ ...options, writeJson: checked === true })
                    }
                  />
                </Field>
              </FieldGroup>
            </FieldSet>

            <Field orientation="horizontal">
              <FieldContent>
                <FieldTitle id={`${segmentId}-label`}>
                  <Trans>Segment by punctuation</Trans>
                </FieldTitle>
                <FieldDescription id={`${segmentId}-description`}>
                  <Trans>
                    When disabled, the system-detected natural audio segments
                    are preserved.
                  </Trans>
                </FieldDescription>
              </FieldContent>
              <Switch
                aria-labelledby={`${segmentId}-label`}
                aria-describedby={`${segmentId}-description`}
                checked={options.segmentByPunctuation}
                onCheckedChange={(checked) =>
                  onChange({ ...options, segmentByPunctuation: checked })
                }
              />
            </Field>
          </FieldGroup>
        </div>
        <SheetFooter>
          <SheetClose render={<Button />}>
            <Trans>Complete</Trans>
          </SheetClose>
        </SheetFooter>
      </SheetContent>
    </Sheet>
  );
}
