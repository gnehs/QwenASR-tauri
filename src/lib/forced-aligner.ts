import type { OptionsState } from "@/types/transcription";

const forcedAlignmentLanguages = new Set([
  "chinese",
  "english",
  "cantonese",
  "french",
  "german",
  "italian",
  "japanese",
  "korean",
  "portuguese",
  "russian",
  "spanish",
]);

export function shouldUseForcedAligner(options: OptionsState) {
  if (!options.writeSrt && !options.writeJson) return false;

  const language = options.language.trim().toLowerCase();
  if (!language || language === "auto") return true;
  if (language === "chinese (simplified)") return true;
  if (language.startsWith("cantonese (")) return true;
  return forcedAlignmentLanguages.has(language);
}
