import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import type { PreviewSettings, PreviewTuning } from "../../../bindings";
import { useSettings } from "../../../hooks/useSettings";
import { Slider } from "../../ui/Slider";

const defaultTuning: PreviewTuning = {
  first_ms: 2000,
  interval_ms: 1000,
  window_ms: 6000,
  max_window_ms: 8000,
  overlap_ms: 1000,
  agreement: 2,
  unstable_edge_ms: 500,
};

const paragraphSeparators: Record<PreviewSettings["paragraph_separator"], string> = {
  new_line: "\n",
  blank_line: "\n\n",
  ellipsis: " … ",
  space: " ",
  dash: " — ",
  divider: "\n• • •\n",
};

const defaults: PreviewSettings = {
  enabled: false,
  recognition: "auto",
  output: "live_preview",
  profile: "balanced",
  finalization: "full_quality",
  tuning: defaultTuning,
  preload: false,
  warmup: false,
  vad_pause_ms: 1000,
  vad_gigaam_endpoint: true,
  vad_paragraphs: false,
  paragraph_layout: "current",
  paragraph_target: 300,
  paragraph_separator: "new_line",
  paragraph_layout_on_retry: false,
};

const numbers: [keyof PreviewTuning, string, number, number, number][] = [
  ["first_ms", "Audio before first pass (ms)", 500, 4000, 50],
  ["interval_ms", "Update interval (ms)", 250, 2500, 50],
  ["window_ms", "Window (ms)", 3000, 20000, 50],
  ["max_window_ms", "Maximum window (ms)", 6000, 30000, 50],
  ["overlap_ms", "Overlap (ms)", 250, 3000, 50],
  ["agreement", "Passes to confirm text", 1, 4, 1],
  ["unstable_edge_ms", "Unconfirmed edge (ms)", 250, 2000, 50],
];

export function PreviewControls() {
  const { getSetting, updateSetting } = useSettings();
  const saved = getSetting("preview") ?? defaults;
  const [result, setResult] = useState<"saved" | "failed" | null>(null);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  return (
    <PreviewForm
      key={JSON.stringify(saved)}
      saved={saved}
      vadEnabled={getSetting("vad_enabled") ?? true}
      gigaamVad={getSetting("vad_backend") === "gigaam"}
      save={async (draft) => {
        setResult(null);
        try {
          await updateSetting("preview", draft);
          setResult("saved");
        } catch {
          setResult("failed");
        }
      }}
      result={result}
      clearResult={() => setResult(null)}
      advancedOpen={advancedOpen}
      setAdvancedOpen={setAdvancedOpen}
    />
  );
}

function PreviewForm({
  saved,
  vadEnabled,
  gigaamVad,
  save,
  result,
  clearResult,
  advancedOpen,
  setAdvancedOpen,
}: {
  saved: PreviewSettings;
  vadEnabled: boolean;
  gigaamVad: boolean;
  save: (draft: PreviewSettings) => Promise<void>;
  result: "saved" | "failed" | null;
  clearResult: () => void;
  advancedOpen: boolean;
  setAdvancedOpen: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState(saved);
  const [saving, setSaving] = useState(false);
  const [invalid, setInvalid] = useState(false);
  const vadChunking = draft.recognition === "vad_chunking";
  const gigaamEndpoint = gigaamVad && (draft.vad_gigaam_endpoint ?? true);
  const slidingWindow =
    draft.recognition === "auto" || draft.recognition === "pseudo_streaming";
  const label = (key: string, value: string) =>
    t(`settings.preview.${key}`, { defaultValue: value });
  const field = "border border-current/20 rounded px-2 py-1 max-w-full";

  async function submit(event: FormEvent) {
    event.preventDefault();
    const v = slidingWindow ? draft.tuning : saved.tuning;
    if (
      v.window_ms > v.max_window_ms ||
      v.overlap_ms + v.unstable_edge_ms >= v.window_ms
    ) {
      setInvalid(true);
      return;
    }
    setInvalid(false);
    setSaving(true);
    try {
      await save({ ...draft, tuning: v });
    } finally {
      setSaving(false);
    }
  }

  return (
    <form className="px-4 py-3" onSubmit={submit} onChange={clearResult}>
      <fieldset className="space-y-3" disabled={saving}>
        <div className="font-medium">{label("title", "Live recognition")}</div>
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            checked={draft.enabled}
            onChange={(event) =>
              setDraft({ ...draft, enabled: event.target.checked })
            }
          />
          {label("enabled", "Enable experimental recognition modes")}
        </label>
        {draft.enabled && (
          <div className="grid gap-3 sm:grid-cols-3">
            <label className="grid gap-1">
              {label("recognition", "Recognition")}
              <select
                className={field}
                value={draft.recognition}
                onChange={(event) => {
                  const recognition = event.target
                    .value as PreviewSettings["recognition"];
                  setDraft({
                    ...draft,
                    recognition,
                    output:
                      recognition === "vad_chunking" &&
                      draft.output === "standard"
                        ? "live_preview"
                        : draft.output,
                  });
                }}
              >
                <option value="auto">{label("auto", "Auto")}</option>
                <option value="native_streaming">
                  {label("native_streaming", "Native Streaming")}
                </option>
                <option value="pseudo_streaming">
                  {label("sliding_window", "Sliding Window")}
                </option>
                <option value="vad_chunking">
                  {label("vad_chunking", "VAD Chunking")}
                </option>
                <option value="standard">
                  {label("standard", "Standard")}
                </option>
              </select>
            </label>
            <label className="grid gap-1">
              {label("output", "Output")}
              <select
                className={field}
                value={draft.output}
                onChange={(event) =>
                  setDraft({
                    ...draft,
                    output: event.target.value as PreviewSettings["output"],
                  })
                }
              >
                <option value="live_preview">
                  {label("live_preview", "Live Preview")}
                </option>
                <option value="background_recognition">
                  {label("background_recognition", "Background Recognition")}
                </option>
                {!vadChunking && (
                  <option value="standard">
                    {label("standard", "Standard")}
                  </option>
                )}
              </select>
            </label>
            {slidingWindow && (
              <label className="grid gap-1">
                {label("profile", "Performance profile")}
                <select
                  className={field}
                  value={draft.profile}
                  onChange={(event) =>
                    setDraft({
                      ...draft,
                      profile: event.target.value as PreviewSettings["profile"],
                    })
                  }
                >
                  {(
                    [
                      "Fast",
                      "Balanced",
                      "Quality",
                      "Adaptive",
                      "Custom",
                    ] as const
                  ).map((name) => (
                    <option key={name} value={name.toLowerCase()}>
                      {label(name.toLowerCase(), name)}
                    </option>
                  ))}
                </select>
              </label>
            )}
          </div>
        )}
        {draft.enabled && vadChunking && gigaamVad && (
          <label className="grid gap-1">
            {label("vad_end_method", "Insert phrases")}
            <select
              className={field}
              disabled={!vadEnabled}
              value={gigaamEndpoint ? "gigaam" : "pause"}
              onChange={(event) =>
                setDraft({ ...draft, vad_gigaam_endpoint: event.target.value === "gigaam" })
              }
            >
              <option value="gigaam">{label("vad_end_gigaam", "At GigaAM phrase boundaries")}</option>
              <option value="pause">{label("vad_end_pause", "After the configured pause")}</option>
            </select>
          </label>
        )}
        {draft.enabled && vadChunking && !gigaamEndpoint && (
          <Slider
            label={label("vad_pause", "Pause between phrases")}
            description={label(
              "vad_pause_description",
              "Silence required to close a phrase during dictation.",
            )}
            value={draft.vad_pause_ms}
            onChange={(value) => setDraft({ ...draft, vad_pause_ms: value })}
            min={500}
            max={2000}
            step={100}
            disabled={!vadEnabled}
            grouped
            formatValue={(value) => `${(value / 1000).toFixed(1)} s`}
            onReset={() => {
              clearResult();
              setDraft({ ...draft, vad_pause_ms: defaults.vad_pause_ms });
            }}
          />
        )}
        {draft.enabled && vadChunking && !vadEnabled && (
          <p role="status">
            {label(
              "vad_required",
              "VAD Chunking uses Standard while voice activity detection is off.",
            )}
          </p>
        )}
        {draft.enabled && vadChunking && draft.paragraph_layout === "current" && (
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={draft.vad_paragraphs}
              disabled={!vadEnabled}
              onChange={(event) =>
                setDraft({ ...draft, vad_paragraphs: event.target.checked })
              }
            />
            {t("settings.advanced.vadParagraphs")}
          </label>
        )}
        <label className="grid gap-1">
          {t("settings.advanced.paragraphLayout")}
          <select
            className={field}
            value={draft.paragraph_layout}
            onChange={(event) =>
              setDraft({
                ...draft,
                paragraph_layout: event.target.value as PreviewSettings["paragraph_layout"],
              })
            }
          >
            <option value="current">{t("settings.advanced.paragraphCurrent")}</option>
            <option value="sequential">{t("settings.advanced.paragraphSequential")}</option>
            <option value="global">{t("settings.advanced.paragraphGlobal")}</option>
          </select>
        </label>
        <ul className="list-disc space-y-1 pl-5 text-sm opacity-80">
          <li>{t("settings.advanced.paragraphCurrentDescription")}</li>
          <li>{t("settings.advanced.paragraphSequentialDescription")}</li>
          <li>{t("settings.advanced.paragraphGlobalDescription")}</li>
        </ul>
        <p className="text-sm opacity-80">{t("settings.advanced.paragraphLayoutExample")}</p>
        {draft.paragraph_layout !== "current" && (
          <Slider
            label={t("settings.advanced.paragraphTarget")}
            description={t("settings.advanced.paragraphTargetDescription")}
            value={draft.paragraph_target}
            onChange={(value) => setDraft({ ...draft, paragraph_target: value })}
            min={120}
            max={1000}
            step={10}
            grouped
            onReset={() => setDraft({ ...draft, paragraph_target: defaults.paragraph_target })}
          />
        )}
        <label className="grid gap-1">
          {t("settings.advanced.paragraphSeparator")}
          <select
            className={field}
            value={draft.paragraph_separator}
            onChange={(event) =>
              setDraft({
                ...draft,
                paragraph_separator: event.target.value as PreviewSettings["paragraph_separator"],
              })
            }
          >
            <option value="new_line">{t("settings.advanced.paragraphNewLine")}</option>
            <option value="blank_line">{t("settings.advanced.paragraphBlankLine")}</option>
            <option value="ellipsis">{t("settings.advanced.paragraphEllipsis")}</option>
            <option value="space">{t("settings.advanced.paragraphSpace")}</option>
            <option value="dash">{t("settings.advanced.paragraphDash")}</option>
            <option value="divider">{t("settings.advanced.paragraphDivider")}</option>
          </select>
          <span className="whitespace-pre-wrap rounded border border-current/15 px-2 py-1 text-sm">
            {t("settings.advanced.paragraphFirstExample")}
            {paragraphSeparators[draft.paragraph_separator]}
            {t("settings.advanced.paragraphSecondExample")}
          </span>
        </label>
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            checked={draft.paragraph_layout_on_retry}
            onChange={(event) =>
              setDraft({ ...draft, paragraph_layout_on_retry: event.target.checked })
            }
          />
          {t("settings.advanced.paragraphLayoutOnRetry")}
        </label>
        <p className="text-sm opacity-80">
          {t("settings.advanced.paragraphLayoutOnRetryDescription")}
        </p>
        {draft.enabled && (
          <details
            className="space-y-3"
            open={advancedOpen}
            onToggle={(event) => setAdvancedOpen(event.currentTarget.open)}
          >
            <summary>{label("advanced", "Advanced preview settings")}</summary>
            {slidingWindow && (
              <label className="grid gap-1">
                {label("finalization", "Final recognition")}
                <select
                  className={field}
                  value={draft.finalization}
                  onChange={(event) =>
                    setDraft({
                      ...draft,
                      finalization: event.target
                        .value as PreviewSettings["finalization"],
                    })
                  }
                >
                  <option value="full_quality">
                    {label("full_quality", "Full Quality")}
                  </option>
                  <option value="reuse_preview">
                    {label("reuse_preview", "Reuse Preview")}
                  </option>
                  <option value="adaptive">
                    {label("adaptive", "Adaptive")}
                  </option>
                </select>
              </label>
            )}
            {slidingWindow && draft.profile === "custom" && (
              <div className="grid gap-3 sm:grid-cols-2">
                {numbers.map(([key, text, min, max, step]) => (
                  <label key={key} className="grid gap-1">
                    {label(key, text)}
                    <input
                      className={field}
                      type="number"
                      min={min}
                      max={max}
                      step={step}
                      required
                      value={
                        Number.isNaN(draft.tuning[key]) ? "" : draft.tuning[key]
                      }
                      onChange={(event) =>
                        setDraft({
                          ...draft,
                          tuning: {
                            ...draft.tuning,
                            [key]: event.target.valueAsNumber,
                          },
                        })
                      }
                    />
                  </label>
                ))}
              </div>
            )}
            <label className="flex items-center gap-2">
              <input
                type="checkbox"
                checked={draft.preload}
                onChange={(event) =>
                  setDraft({ ...draft, preload: event.target.checked })
                }
              />
              {label("preload", "Load selected model on startup")}
            </label>
            <label className="flex items-center gap-2">
              <input
                type="checkbox"
                checked={draft.warmup}
                onChange={(event) =>
                  setDraft({ ...draft, warmup: event.target.checked })
                }
              />
              {label("warmup", "Warm up the model after loading")}
            </label>
            {slidingWindow && (
              <button
                className={field}
                type="button"
                onClick={() => {
                  clearResult();
                  setDraft({
                    ...draft,
                    profile: "balanced",
                    tuning: defaultTuning,
                  });
                  setInvalid(false);
                }}
              >
                {label("reset", "Reset preview tuning")}
              </button>
            )}
          </details>
        )}
        {invalid && (
          <p role="alert">
            {label(
              "invalid",
              "Check the maximum window, overlap and unconfirmed edge.",
            )}
          </p>
        )}
        <button
          className={`${field} disabled:opacity-50`}
          type="submit"
          disabled={saving || JSON.stringify(saved) === JSON.stringify(draft)}
        >
          {saving ? t("common.loading") : label("apply", "Apply")}
        </button>
        {result === "saved" && (
          <p role="status">{label("saved", "Settings applied.")}</p>
        )}
        {result === "failed" && (
          <p role="alert">
            {label("save_failed", "Could not apply settings. Try again.")}
          </p>
        )}
      </fieldset>
    </form>
  );
}
