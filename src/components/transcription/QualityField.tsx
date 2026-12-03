import { useId, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { useLingui as useLinguiRuntime } from "@lingui/react";
import { Trans, useLingui } from "@lingui/react/macro";

import {
  Field,
  FieldContent,
  FieldDescription,
  FieldLabel,
  FieldTitle,
} from "@/components/ui/field";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import {
  defaultQualityPresetId,
  findQualityPreset,
  qualityPresets,
  type QualityPresetId,
} from "@/lib/quality-presets";
import { cn } from "@/lib/utils";
import type {
  AsrPrecision,
  ModelStatus,
  TaskDraft,
} from "@/types/transcription";

const presetCopy: Record<
  QualityPresetId,
  { title: MessageDescriptor; description: MessageDescriptor }
> = {
  fastest: {
    title: msg`最快`,
    description: msg`0.6B 模型・8-bit。速度最快、下載最小，但較容易聽錯字。`,
  },
  fast: {
    title: msg`快速`,
    description: msg`1.7B 模型・4-bit。比「最快」準確，速度也比「均衡」快。`,
  },
  balanced: {
    title: msg`均衡`,
    description: msg`1.7B 模型・8-bit。準確度幾乎等同最高品質，速度更快。`,
  },
  best: {
    title: msg`最高品質`,
    description: msg`1.7B 模型・完整精度。最準確，但速度最慢。`,
  },
};

const precisionOptions: { value: AsrPrecision; label: MessageDescriptor }[] = [
  { value: "full", label: msg`完整精度` },
  { value: "int8", label: msg`8-bit` },
  { value: "int4", label: msg`4-bit` },
];

const lastStopIndex = qualityPresets.length - 1;

export function QualityField({
  models,
  modelId,
  precision,
  onTaskDraftChange,
}: {
  models: ModelStatus[];
  modelId: string;
  precision: AsrPrecision;
  onTaskDraftChange: Dispatch<SetStateAction<TaskDraft>>;
}) {
  const { t } = useLingui();
  const { _ } = useLinguiRuntime();
  const customId = useId();
  const [isCustom, setCustom] = useState(
    () => !findQualityPreset(modelId, precision),
  );

  const activePreset = findQualityPreset(modelId, precision);
  const activeIndex = qualityPresets.findIndex(
    (preset) => preset.id === activePreset?.id,
  );
  const activeCopy = activePreset
    ? presetCopy[activePreset.id as QualityPresetId]
    : undefined;
  const activeModel = activePreset
    ? models.find((model) => model.id === activePreset.modelId)
    : undefined;
  const missingModelTitle = activeModel?.installed ? null : activeModel?.title;
  const missingModelSize = activeModel?.sizeHint;

  function selectStop(index: number) {
    const preset = qualityPresets[index];
    if (!preset) return;
    onTaskDraftChange((current) => ({
      ...current,
      modelId: preset.modelId,
      options: { ...current.options, asrPrecision: preset.precision },
    }));
  }

  function toggleCustom(checked: boolean) {
    setCustom(checked);
    if (!checked && !activePreset) {
      const fallback = qualityPresets.findIndex(
        (preset) => preset.id === defaultQualityPresetId,
      );
      selectStop(fallback);
    }
  }

  const modelItems = models.map((model) => ({
    label: model.title,
    value: model.id,
  }));
  const precisionItems = precisionOptions.map((option) => ({
    label: _(option.label),
    value: option.value,
  }));
  const draftModel = models.find((model) => model.id === modelId);

  return (
    <>
      <Field>
        <FieldLabel>
          <Trans>速度與品質</Trans>
        </FieldLabel>
        <div
          className={cn(
            "px-1",
            !activePreset &&
              "[&_[data-slot=slider-range]]:invisible [&_[data-slot=slider-thumb]]:invisible",
          )}
        >
          <Slider
            min={0}
            max={lastStopIndex}
            step={1}
            value={Math.max(activeIndex, 0)}
            disabled={isCustom}
            onValueChange={(value) =>
              selectStop(Array.isArray(value) ? value[0] : value)
            }
            thumbProps={{
              "aria-label": t`速度與品質`,
              getAriaValueText: (_formatted, value) =>
                _(presetCopy[qualityPresets[value].id].title),
            }}
          />
          <div className="relative mt-2 h-5 text-xs">
            {qualityPresets.map((preset, index) => (
              <button
                key={preset.id}
                type="button"
                tabIndex={-1}
                disabled={isCustom}
                onClick={() => selectStop(index)}
                className={cn(
                  "absolute top-0 whitespace-nowrap disabled:cursor-not-allowed",
                  index === activeIndex
                    ? "font-medium text-foreground"
                    : "text-muted-foreground",
                )}
                style={{
                  left: `calc(6px + (100% - 12px) * ${index / lastStopIndex})`,
                  transform: `translateX(${
                    index === 0
                      ? "-6px"
                      : index === lastStopIndex
                        ? "calc(-100% + 6px)"
                        : "-50%"
                  })`,
                }}
              >
                {_(presetCopy[preset.id].title)}
              </button>
            ))}
          </div>
        </div>
        {activeCopy ? (
          <FieldDescription>
            {_(activeCopy.description)}
            {missingModelTitle ? (
              <> {t`需要下載 ${missingModelTitle}（${missingModelSize}）。`}</>
            ) : null}
          </FieldDescription>
        ) : null}
      </Field>

      <Field orientation="horizontal">
        <FieldContent>
          <FieldTitle id={`${customId}-label`}>
            <Trans>自訂模型與精度</Trans>
          </FieldTitle>
        </FieldContent>
        <Switch
          aria-labelledby={`${customId}-label`}
          checked={isCustom}
          onCheckedChange={toggleCustom}
        />
      </Field>

      {isCustom ? (
        <>
          <Field>
            <FieldLabel>
              <Trans>轉錄模型</Trans>
            </FieldLabel>
            <Select
              items={modelItems}
              value={modelId}
              onValueChange={(value) =>
                onTaskDraftChange((current) => ({
                  ...current,
                  modelId: String(value),
                }))
              }
            >
              <SelectTrigger className="w-full" aria-label={t`轉錄模型`}>
                <SelectValue>
                  {draftModel?.title ?? <Trans>選擇轉錄模型</Trans>}
                </SelectValue>
              </SelectTrigger>
              <SelectContent alignItemWithTrigger={false}>
                <SelectGroup>
                  {models.map((model) => (
                    <SelectItem key={model.id} value={model.id}>
                      {model.title}
                    </SelectItem>
                  ))}
                </SelectGroup>
              </SelectContent>
            </Select>
          </Field>
          <Field>
            <FieldLabel>
              <Trans>模型精度</Trans>
            </FieldLabel>
            <Select
              items={precisionItems}
              value={precision}
              onValueChange={(value) =>
                onTaskDraftChange((current) => ({
                  ...current,
                  options: {
                    ...current.options,
                    asrPrecision: value as AsrPrecision,
                  },
                }))
              }
            >
              <SelectTrigger className="w-full" aria-label={t`模型精度`}>
                <SelectValue>
                  {
                    precisionItems.find((item) => item.value === precision)
                      ?.label
                  }
                </SelectValue>
              </SelectTrigger>
              <SelectContent alignItemWithTrigger={false}>
                <SelectGroup>
                  {precisionItems.map((item) => (
                    <SelectItem key={item.value} value={item.value}>
                      {item.label}
                    </SelectItem>
                  ))}
                </SelectGroup>
              </SelectContent>
            </Select>
          </Field>
        </>
      ) : null}
    </>
  );
}
