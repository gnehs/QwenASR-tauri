import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";

import type { OptionsState, SelectOption } from "@/types/transcription";

export const languageItems: SelectOption[] = [
  { label: "自動偵測", value: "auto" },
  { label: "繁體中文 / Chinese", value: "Chinese" },
  { label: "簡體中文 / Simplified Chinese", value: "Chinese (Simplified)" },
  { label: "English", value: "English" },
  { label: "粵語 / Cantonese", value: "Cantonese" },
  { label: "阿拉伯文 / Arabic", value: "Arabic" },
  { label: "德文 / German", value: "German" },
  { label: "法文 / French", value: "French" },
  { label: "西班牙文 / Spanish", value: "Spanish" },
  { label: "葡萄牙文 / Portuguese", value: "Portuguese" },
  { label: "印尼文 / Indonesian", value: "Indonesian" },
  { label: "義大利文 / Italian", value: "Italian" },
  { label: "韓文 / Korean", value: "Korean" },
  { label: "俄文 / Russian", value: "Russian" },
  { label: "泰文 / Thai", value: "Thai" },
  { label: "越南文 / Vietnamese", value: "Vietnamese" },
  { label: "日文 / Japanese", value: "Japanese" },
  { label: "土耳其文 / Turkish", value: "Turkish" },
  { label: "印地文 / Hindi", value: "Hindi" },
  { label: "馬來文 / Malay", value: "Malay" },
  { label: "荷蘭文 / Dutch", value: "Dutch" },
  { label: "瑞典文 / Swedish", value: "Swedish" },
  { label: "丹麥文 / Danish", value: "Danish" },
  { label: "芬蘭文 / Finnish", value: "Finnish" },
  { label: "波蘭文 / Polish", value: "Polish" },
  { label: "捷克文 / Czech", value: "Czech" },
  { label: "菲律賓文 / Filipino", value: "Filipino" },
  { label: "波斯文 / Persian", value: "Persian" },
  { label: "希臘文 / Greek", value: "Greek" },
  { label: "匈牙利文 / Hungarian", value: "Hungarian" },
  { label: "馬其頓文 / Macedonian", value: "Macedonian" },
  { label: "羅馬尼亞文 / Romanian", value: "Romanian" },
  { label: "安徽方言 / Anhui", value: "Anhui" },
  { label: "東北方言 / Dongbei", value: "Dongbei" },
  { label: "福建方言 / Fujian", value: "Fujian" },
  { label: "甘肅方言 / Gansu", value: "Gansu" },
  { label: "貴州方言 / Guizhou", value: "Guizhou" },
  { label: "河北方言 / Hebei", value: "Hebei" },
  { label: "河南方言 / Henan", value: "Henan" },
  { label: "湖北方言 / Hubei", value: "Hubei" },
  { label: "湖南方言 / Hunan", value: "Hunan" },
  { label: "江西方言 / Jiangxi", value: "Jiangxi" },
  { label: "寧夏方言 / Ningxia", value: "Ningxia" },
  { label: "山東方言 / Shandong", value: "Shandong" },
  { label: "陝西方言 / Shaanxi", value: "Shaanxi" },
  { label: "山西方言 / Shanxi", value: "Shanxi" },
  { label: "四川方言 / Sichuan", value: "Sichuan" },
  { label: "天津方言 / Tianjin", value: "Tianjin" },
  { label: "雲南方言 / Yunnan", value: "Yunnan" },
  { label: "浙江方言 / Zhejiang", value: "Zhejiang" },
  {
    label: "粵語（香港口音） / Cantonese (Hong Kong accent)",
    value: "Cantonese (Hong Kong accent)",
  },
  {
    label: "粵語（廣東口音） / Cantonese (Guangdong accent)",
    value: "Cantonese (Guangdong accent)",
  },
  { label: "吳語 / Wu language", value: "Wu language" },
  { label: "閩南語 / Minnan language", value: "Minnan language" },
];

export const languageLabelMessages: Record<string, MessageDescriptor> = {
  auto: msg`Auto-detect`,
  Chinese: msg`Traditional Chinese`,
  "Chinese (Simplified)": msg`Simplified Chinese`,
  English: msg`English`,
  Cantonese: msg`Cantonese`,
  Arabic: msg`Arabic`,
  German: msg`German`,
  French: msg`French`,
  Spanish: msg`Spanish`,
  Portuguese: msg`Portuguese`,
  Indonesian: msg`Indonesian`,
  Italian: msg`Italian`,
  Korean: msg`Korean`,
  Russian: msg`Russian`,
  Thai: msg`Thai`,
  Vietnamese: msg`Vietnamese`,
  Japanese: msg`Japanese`,
  Turkish: msg`Turkish`,
  Hindi: msg`Hindi`,
  Malay: msg`Malay`,
  Dutch: msg`Dutch`,
  Swedish: msg`Swedish`,
  Danish: msg`Danish`,
  Finnish: msg`Finnish`,
  Polish: msg`Polish`,
  Czech: msg`Czech`,
  Filipino: msg`Filipino`,
  Persian: msg`Persian`,
  Greek: msg`Greek`,
  Hungarian: msg`Hungarian`,
  Macedonian: msg`Macedonian`,
  Romanian: msg`Romanian`,
  Anhui: msg`Anhui dialect`,
  Dongbei: msg`Dongbei dialect`,
  Fujian: msg`Fujian dialect`,
  Gansu: msg`Gansu dialect`,
  Guizhou: msg`Guizhou dialect`,
  Hebei: msg`Hebei dialect`,
  Henan: msg`Henan dialect`,
  Hubei: msg`Hubei dialect`,
  Hunan: msg`Hunan dialect`,
  Jiangxi: msg`Jiangxi dialect`,
  Ningxia: msg`Ningxia dialect`,
  Shandong: msg`Shandong dialect`,
  Shaanxi: msg`Shaanxi dialect`,
  Shanxi: msg`Shanxi dialect`,
  Sichuan: msg`Sichuan dialect`,
  Tianjin: msg`Tianjin dialect`,
  Yunnan: msg`Yunnan dialect`,
  Zhejiang: msg`Zhejiang dialect`,
  "Cantonese (Hong Kong accent)": msg`Cantonese (Hong Kong accent)`,
  "Cantonese (Guangdong accent)": msg`Cantonese (Guangdong accent)`,
  "Wu language": msg`Wu Chinese`,
  "Minnan language": msg`Minnan`,
};

const dialectLanguageValues = new Set([
  "Anhui",
  "Dongbei",
  "Fujian",
  "Gansu",
  "Guizhou",
  "Hebei",
  "Henan",
  "Hubei",
  "Hunan",
  "Jiangxi",
  "Ningxia",
  "Shandong",
  "Shaanxi",
  "Shanxi",
  "Sichuan",
  "Tianjin",
  "Yunnan",
  "Zhejiang",
  "Cantonese (Hong Kong accent)",
  "Cantonese (Guangdong accent)",
  "Wu language",
  "Minnan language",
]);

const languageCategoryMessages = {
  major: msg`Main languages`,
  dialect: msg`Dialects`,
};

export function localizeLanguageItems(
  translate: (message: MessageDescriptor) => string,
): SelectOption[] {
  return languageItems.map((item) => {
    const message = languageLabelMessages[item.value];
    return message ? { ...item, label: translate(message) } : item;
  });
}

export function localizeLanguageGroups(
  translate: (message: MessageDescriptor) => string,
) {
  const items = localizeLanguageItems(translate);

  return [
    {
      id: "major",
      label: translate(languageCategoryMessages.major),
      items: items.filter((item) => !dialectLanguageValues.has(item.value)),
    },
    {
      id: "dialect",
      label: translate(languageCategoryMessages.dialect),
      items: items.filter((item) => dialectLanguageValues.has(item.value)),
    },
  ] as const;
}

export const defaultOptions: OptionsState = {
  language: "auto",
  context: "",
  writeTxt: true,
  writeSrt: true,
  writeJson: false,
  segmentByPunctuation: true,
  autoSkipNonSpeech: true,
  asrPrecision: "int8",
  diarizeSpeakers: false,
};
