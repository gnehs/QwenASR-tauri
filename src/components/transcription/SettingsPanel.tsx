import { useEffect, useState } from "react";
import { i18n } from "@lingui/core";
import { Trans, useLingui } from "@lingui/react/macro";
import { useTheme } from "next-themes";

import {
  Field,
  FieldContent,
  FieldDescription,
  FieldGroup,
  FieldLabel,
} from "@/components/ui/field";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ModelPanel } from "@/components/transcription/ModelPanel";
import { RuntimePanel } from "@/components/transcription/RuntimePanel";
import { SettingsSection } from "@/components/transcription/SettingsSection";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { activateLocale, locales, type Locale } from "@/i18n";
import type {
  DownloadProgress,
  FfmpegStatus,
  ModelStatus,
} from "@/types/transcription";

const themePreferences = ["system", "light", "dark"] as const;
type ThemePreference = (typeof themePreferences)[number];

function isThemePreference(
  value: string | null | undefined,
): value is ThemePreference {
  return (
    value !== null &&
    value !== undefined &&
    themePreferences.includes(value as ThemePreference)
  );
}

export function SettingsPanel({
  models,
  downloadProgress,
  downloadMovingAverageSpeedBytesPerSec,
  isDownloading,
  deletingModelId,
  isTranscribing,
  ffmpeg,
  onDownload,
  onDeleteModel,
  onOpenModelFolder,
  onRedownload,
  onRefresh,
  updateCheckEnabled,
  onUpdateCheckEnabledChange,
}: {
  models: ModelStatus[];
  downloadProgress: DownloadProgress | null;
  downloadMovingAverageSpeedBytesPerSec: number;
  isDownloading: boolean;
  deletingModelId: string | null;
  isTranscribing: boolean;
  ffmpeg: FfmpegStatus;
  onDownload: (modelId?: string) => void;
  onDeleteModel: (modelId: string) => Promise<boolean>;
  onOpenModelFolder: (modelId: string) => Promise<void>;
  onRedownload: (modelId: string) => Promise<void>;
  onRefresh: () => void;
  updateCheckEnabled: boolean;
  onUpdateCheckEnabledChange: (enabled: boolean) => void;
}) {
  const { t } = useLingui();
  const [isChangingLocale, setIsChangingLocale] = useState(false);
  const [isThemeMounted, setIsThemeMounted] = useState(false);
  const { setTheme, theme } = useTheme();
  const activeLocale = (
    i18n.locale in locales ? i18n.locale : "zh-Hant"
  ) as Locale;
  const activeTheme = isThemePreference(theme) ? theme : "system";
  const themeLabels: Record<ThemePreference, string> = {
    system: t`Follow system`,
    light: t`Light`,
    dark: t`Dark`,
  };

  useEffect(() => {
    setIsThemeMounted(true);
  }, []);

  async function handleLocaleChange(value: string | null) {
    if (!value || value === activeLocale) return;

    setIsChangingLocale(true);
    try {
      await activateLocale(value as Locale);
    } finally {
      setIsChangingLocale(false);
    }
  }

  return (
    <Tabs defaultValue="general" className="min-h-0 flex-1 gap-0">
      <div className="px-4 pb-3">
        <TabsList className="w-full">
          <TabsTrigger value="general">
            <Trans>General</Trans>
          </TabsTrigger>
          <TabsTrigger value="models">
            <Trans>Model</Trans>
          </TabsTrigger>
        </TabsList>
      </div>
      <TabsContent value="general" className="min-h-0 flex-1">
        <div className="flex min-h-0 flex-1 scroll-fade flex-col gap-8 overflow-y-auto p-2 pb-6 sm:px-4">
          <SettingsSection
            id="interface-panel-title"
            title={<Trans>Interface</Trans>}
            description={
              <Trans>Choose the interface language and theme.</Trans>
            }
          >
            <FieldGroup>
              <Field>
                <FieldLabel htmlFor="interface-language">
                  <Trans>Language</Trans>
                </FieldLabel>
                <Select
                  value={activeLocale}
                  disabled={isChangingLocale}
                  onValueChange={handleLocaleChange}
                >
                  <SelectTrigger
                    id="interface-language"
                    className="w-full"
                    aria-label={t`Interface language`}
                  >
                    <SelectValue>{locales[activeLocale]}</SelectValue>
                  </SelectTrigger>
                  <SelectContent alignItemWithTrigger={false}>
                    <SelectGroup>
                      {Object.entries(locales).map(([value, label]) => (
                        <SelectItem key={value} value={value}>
                          {label}
                        </SelectItem>
                      ))}
                    </SelectGroup>
                  </SelectContent>
                </Select>
              </Field>
              <Field>
                <FieldLabel htmlFor="interface-theme">
                  <Trans>Theme</Trans>
                </FieldLabel>
                <Select
                  value={isThemeMounted ? activeTheme : null}
                  disabled={!isThemeMounted}
                  onValueChange={(value) => {
                    if (isThemePreference(value)) {
                      setTheme(value);
                    }
                  }}
                >
                  <SelectTrigger
                    id="interface-theme"
                    className="w-full"
                    aria-label={t`Theme`}
                  >
                    <SelectValue placeholder={t`Loading…`}>
                      {isThemeMounted ? themeLabels[activeTheme] : undefined}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent alignItemWithTrigger={false}>
                    <SelectGroup>
                      {themePreferences.map((value) => (
                        <SelectItem key={value} value={value}>
                          {themeLabels[value]}
                        </SelectItem>
                      ))}
                    </SelectGroup>
                  </SelectContent>
                </Select>
              </Field>
            </FieldGroup>
          </SettingsSection>
          <SettingsSection
            id="updates-panel-title"
            title={<Trans>Updates</Trans>}
            description={<Trans>Get notified when a new version is out.</Trans>}
          >
            <Field orientation="horizontal">
              <FieldContent>
                <FieldLabel htmlFor="update-check">
                  <Trans>Check for updates automatically</Trans>
                </FieldLabel>
                <FieldDescription id="update-check-description">
                  <Trans>
                    Asks GitHub for the latest version at most once a day.
                  </Trans>
                </FieldDescription>
              </FieldContent>
              <Switch
                id="update-check"
                aria-describedby="update-check-description"
                checked={updateCheckEnabled}
                onCheckedChange={onUpdateCheckEnabledChange}
              />
            </Field>
          </SettingsSection>
          <RuntimePanel ffmpeg={ffmpeg} />
        </div>
      </TabsContent>
      <TabsContent value="models" className="min-h-0 flex-1">
        <div className="min-h-0 flex-1 scroll-fade overflow-y-auto p-2 pb-6 sm:px-4">
          <ModelPanel
            models={models}
            downloadProgress={downloadProgress}
            downloadMovingAverageSpeedBytesPerSec={
              downloadMovingAverageSpeedBytesPerSec
            }
            isDownloading={isDownloading}
            deletingModelId={deletingModelId}
            isTranscribing={isTranscribing}
            onDownload={onDownload}
            onDeleteModel={onDeleteModel}
            onOpenModelFolder={onOpenModelFolder}
            onRedownload={onRedownload}
            onRefresh={onRefresh}
          />
        </div>
      </TabsContent>
    </Tabs>
  );
}
