import type { AsrPrecision } from "@/types/transcription";

export type QualityPreset = {
  id: string;
  modelId: string;
  precision: AsrPrecision;
};

export const qualityPresets = [
  { id: "fastest", modelId: "qwen3-asr-0.6b", precision: "int8" },
  { id: "fast", modelId: "qwen3-asr-1.7b", precision: "int4" },
  { id: "balanced", modelId: "qwen3-asr-1.7b", precision: "int8" },
  { id: "best", modelId: "qwen3-asr-1.7b", precision: "full" },
] as const satisfies readonly QualityPreset[];

export type QualityPresetId = (typeof qualityPresets)[number]["id"];

export const defaultQualityPresetId: QualityPresetId = "balanced";

export function findQualityPreset(
  modelId: string,
  precision: AsrPrecision,
): QualityPreset | undefined {
  return qualityPresets.find(
    (preset) => preset.modelId === modelId && preset.precision === precision,
  );
}
