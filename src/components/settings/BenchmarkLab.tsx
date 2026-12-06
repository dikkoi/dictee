import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";
import { commands } from "@/bindings";

type Model = { id: string; name: string; engine: string; streaming: boolean };
type Catalog = { models: Model[]; vulkan: boolean; gigaam_vad: boolean };
type Clip = { key: string; title: string; history_id?: number; path?: string };
type Vad = "silero" | "earshot" | "gigaam" | "off";
type Mode = "standard" | "auto" | "native_streaming" | "pseudo_streaming" | "vad_chunking";
type Backend = "cpu" | "vulkan";
type PhraseEnd = "gigaam" | "pause";
type Feed = "live" | "fast" | "file";
type Run = {
  model: Model; clip: Clip; vad: Vad; mode: Mode;
  live: boolean; fast: boolean; backend: Backend; context: number | null; phrase_end: PhraseEnd | null;
};
type Outcome = {
  text: string; actual_mode: string; device: string; fallback: string | null;
  audio_ms: number; kept_ms: number; load_ms: number; vad_ms: number; decode_ms: number; first_text_ms: number | null;
  total_ms: number; stop_to_text_ms: number | null; chunks: number | null;
  pause_ms: number | null;
  preview: { finalization: string; passes: number; skipped: number; confirmed_ms: number; reused_ms: number } | null;
};
type Row = { run: Run; outcome?: Outcome; error?: string };

const modeLabels: Record<Mode, string> = {
  standard: "Standard", auto: "Auto", native_streaming: "Native Streaming",
  pseudo_streaming: "Sliding Window", vad_chunking: "VAD Chunking",
};
const vadLabels: Record<Vad, string> = { silero: "Silero", earshot: "Earshot", gigaam: "GigaAM", off: "Без VAD" };
const feedLabels: Record<Feed, string> = {
  live: "Имитация диктовки · Real-time",
  fast: "Имитация диктовки · Fast Simulation",
  file: "Файл целиком",
};

const useRuns = create<{ rows: Row[]; running: boolean; stopping: boolean; total: number }>(() => ({
  rows: [], running: false, stopping: false, total: 0,
}));

async function runBatch(runs: Run[]) {
  if (useRuns.getState().running) return;
  useRuns.setState({ rows: [], running: true, stopping: false, total: runs.length });
  try {
    for (const run of runs) {
      if (useRuns.getState().stopping) break;
      let row: Row;
      try {
        const outcome = await invoke<Outcome>("benchmark_run", { case: {
          history_id: run.clip.history_id ?? null, path: run.clip.path ?? null, model: run.model.id,
          vad: run.vad === "off" ? null : run.vad, mode: run.mode, live: run.live, fast: run.fast,
          vulkan: run.backend === "vulkan", context_ms: run.context, phrase_end: run.phrase_end,
        } });
        row = { run, outcome };
      } catch (error) {
        row = { run, error: String(error) };
      }
      useRuns.setState(({ rows }) => ({ rows: [...rows, row] }));
    }
  } finally {
    useRuns.setState({ running: false, stopping: false });
  }
}

function Choices<T extends string | number>({ title, items, selected, change, disabled }: {
  title: string; items: { value: T; label: string }[]; selected: T[];
  change: (next: T[]) => void; disabled?: boolean;
}) {
  return (
    <fieldset disabled={disabled} className="space-y-2 min-w-0">
      <legend className="font-semibold mb-1">{title}</legend>
      {items.length > 0 && (
        <button type="button" className="text-xs text-ink-3 underline"
          onClick={() => change(items.every(({ value }) => selected.includes(value)) ? [] : items.map(({ value }) => value))}>
          {items.every(({ value }) => selected.includes(value)) ? "Снять всё" : "Выбрать всё"}
        </button>
      )}
      <div className="flex flex-wrap gap-x-4 gap-y-2">
        {items.map(({ value, label }) => (
          <label key={value} className="inline-flex items-center gap-2">
            <input type="checkbox" checked={selected.includes(value)}
              onChange={(event) => change(event.target.checked ? [...selected, value] : selected.filter((item) => item !== value))} />
            <span className="break-words">{label}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

export function BenchmarkLab() {
  const { t } = useTranslation();
  const [catalog, setCatalog] = useState<Catalog>();
  const [clips, setClips] = useState<Clip[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [engines, setEngines] = useState(["transcribe.cpp", "audio.cpp"]);
  const [models, setModels] = useState<string[]>([]);
  const [vads, setVads] = useState<Vad[]>(["silero", "gigaam"]);
  const [modes, setModes] = useState<Mode[]>(["standard", "native_streaming"]);
  const [backends, setBackends] = useState<Backend[]>(["vulkan"]);
  const [contexts, setContexts] = useState([640]);
  const [feeds, setFeeds] = useState<Feed[]>(["live"]);
  const [phraseEnds, setPhraseEnds] = useState<PhraseEnd[]>(["gigaam", "pause"]);
  const [error, setError] = useState("");
  const [logOpen, setLogOpen] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [exportStatus, setExportStatus] = useState("");
  const { rows, running, stopping, total } = useRuns();

  useEffect(() => {
    let active = true;
    Promise.all([invoke<Catalog>("benchmark_catalog"), commands.getHistoryEntries(null, null)])
      .then(([inventory, history]) => {
        if (!active) return;
        if (history.status === "error") throw new Error(history.error);
        setCatalog(inventory);
        setModels(inventory.models.map((model) => model.id));
        setBackends([inventory.vulkan ? "vulkan" : "cpu"]);
        setVads(inventory.gigaam_vad ? ["silero", "gigaam"] : ["silero"]);
        const saved = history.data.entries.filter((entry) => entry.saved);
        setClips(saved.map((entry) => ({ key: String(entry.id), history_id: entry.id,
          title: entry.title || entry.source_name || new Date(entry.timestamp * 1000).toLocaleString() })));
      })
      .catch((reason) => { if (active) setError(String(reason)); });
    return () => { active = false; };
  }, []);

  const runs = useMemo(() => {
    const cases: Run[] = [];
    for (const clip of clips.filter((item) => selected.includes(item.key))) {
      for (const model of catalog?.models.filter((item) => engines.includes(item.engine) && models.includes(item.id)) ?? []) {
        for (const feed of feeds) for (const mode of modes) for (const vad of vads) for (const backend of backends) {
          const live = feed !== "file";
          const fast = feed === "fast";
          if (feed !== "live" && mode !== "standard" && mode !== "vad_chunking") continue;
          if (mode === "native_streaming" && !model.streaming) continue;
          if (mode === "vad_chunking" && vad === "off") continue;
          const sizes = live && mode === "native_streaming" && model.engine === "audio.cpp" ? contexts : [null];
          const endings = live && mode === "vad_chunking" && vad === "gigaam" ? phraseEnds : [null];
          for (const context of sizes) for (const phrase_end of endings) {
            cases.push({ clip, model, vad, mode, live, fast, backend, context, phrase_end });
          }
        }
      }
    }
    return cases;
  }, [catalog, clips, selected, engines, models, feeds, modes, vads, backends, contexts, phraseEnds]);

  async function importWav() {
    try {
      const paths = await open({ multiple: true, filters: [{ name: "WAV", extensions: ["wav"] }] });
      if (!paths) return;
      const wavs = (Array.isArray(paths) ? paths : [paths]).map((path) => ({
        key: path, path, title: path.split(/[\\/]/).pop() ?? path,
      }));
      setClips((current) => [...current, ...wavs.filter((wav) => !current.some(({ key }) => key === wav.key))]);
      setSelected((current) => [...new Set([...current, ...wavs.map(({ key }) => key)])]);
    } catch (reason) { setError(String(reason)); }
  }

  const phraseEndLabels: Record<PhraseEnd, string> = {
    gigaam: t("settings.preview.vad_end_gigaam", "At GigaAM phrase boundaries"),
    pause: t("settings.preview.vad_end_pause", "After the configured pause"),
  };
  const label = (r: Run, outcome?: Outcome) => [r.model.name, vadLabels[r.vad], modeLabels[r.mode],
    feedLabels[r.fast ? "fast" : r.live ? "live" : "file"], r.backend.toUpperCase(), r.context ? `${r.context} мс` : "",
    r.phrase_end ? phraseEndLabels[r.phrase_end] : "", outcome?.pause_ms ? `${outcome.pause_ms} мс` : "",
  ].filter(Boolean).join(" · ");
  const fullLog = () => JSON.stringify(rows, null, 2);
  const download = async () => {
    setExporting(true);
    setExportStatus("");
    try {
      const path = await invoke<string | null>("benchmark_export", { json: fullLog() });
      if (path) setExportStatus(`Сохранено: ${path}`);
    } catch (reason) {
      setExportStatus(`Не удалось сохранить журнал: ${String(reason)}`);
    } finally {
      setExporting(false);
    }
  };
  const choices = <T extends string>(source: Record<T, string>) =>
    (Object.keys(source) as T[]).map((value) => ({ value, label: source[value] }));

  return (
    <div className="w-full max-w-5xl space-y-5 pb-6 text-sm">
      <h1 className="text-xl font-semibold">Benchmark Lab</h1>
      {error && <p role="alert">{error}</p>}
      <section className="space-y-3 border border-line rounded-lg p-4">
        <Choices title="Записи" items={clips.map(({ key, title }) => ({ value: key, label: title }))}
          selected={selected} change={setSelected} disabled={running} />
        {!clips.length && <p className="text-ink-3">Поставь звёздочку записи в Истории или добавь WAV.</p>}
        <button type="button" disabled={running} onClick={importWav} className="px-3 py-1 border border-line rounded">Добавить WAV</button>
      </section>
      <section className="grid gap-4 sm:grid-cols-2 border border-line rounded-lg p-4">
        <Choices title="Движки" items={[...new Set(catalog?.models.map((model) => model.engine))].map((value) => ({ value, label: value }))}
          selected={engines} change={setEngines} disabled={running} />
        <Choices title="Модели" items={(catalog?.models ?? []).filter((m) => engines.includes(m.engine)).map((m) => ({ value: m.id, label: m.name }))}
          selected={models} change={setModels} disabled={running} />
        <Choices title="Детектор речи" items={choices(vadLabels).filter(({ value }) => value !== "gigaam" || catalog?.gigaam_vad)}
          selected={vads} change={setVads} disabled={running} />
        <Choices title="Распознавание" items={choices(modeLabels)} selected={modes} change={setModes} disabled={running} />
        {modes.includes("vad_chunking") && (feeds.includes("live") || feeds.includes("fast")) && vads.includes("gigaam") && catalog?.gigaam_vad && (
          <Choices title={t("settings.preview.vad_end_method", "Insert phrases")} items={choices(phraseEndLabels)}
            selected={phraseEnds} change={setPhraseEnds} disabled={running} />
        )}
        <Choices title="Подача аудио" items={choices(feedLabels)}
          selected={feeds} change={setFeeds} disabled={running} />
        <Choices title="Вычисление" items={choices<Backend>({ cpu: "CPU", vulkan: "Vulkan" }).filter(({ value }) => value === "cpu" || catalog?.vulkan)}
          selected={backends} change={setBackends} disabled={running} />
        {modes.includes("native_streaming") && engines.includes("audio.cpp") && feeds.includes("live") && (
          <Choices title="Контекст audio.cpp" items={[160, 320, 640].map((value) => ({ value, label: `${value} мс` }))}
            selected={contexts} change={setContexts} disabled={running} />
        )}
      </section>
      <div className="flex flex-wrap items-center gap-3">
        <button type="button" disabled={running || runs.length === 0} onClick={() => void runBatch(runs)}
          className="px-3 py-1.5 border border-line rounded font-semibold disabled:opacity-50">Прогон</button>
        <span role="status">{running ? `Готово ${rows.length} из ${total}` : `Запусков: ${runs.length}`}</span>
        {running && <button type="button" disabled={stopping} onClick={() => useRuns.setState({ stopping: true })}>
          {stopping ? "Остановка после текущего прогона…" : "Остановить после текущего"}
        </button>}
      </div>
      {!!rows.length && (
        <section className="space-y-3">
          <div className="flex gap-4">
            <button type="button" onClick={() => setLogOpen(!logOpen)}>{logOpen ? "Скрыть журнал" : "Показать журнал"}</button>
            <button type="button" onClick={() => void download()} disabled={exporting}>Экспорт JSON</button>
          </div>
          {exportStatus && <p role="status" className="break-all">{exportStatus}</p>}
          <div className="overflow-x-auto">
            <table className="w-full text-left">
              <thead><tr className="border-b border-line">
                <th>Запись и настройки</th><th>Фактически</th><th className="text-right">Загрузка</th>
                <th className="text-right">VAD</th><th className="text-right">Декодер</th><th className="text-right">Всего</th><th className="text-right">До текста*</th>
              </tr></thead>
              <tbody>{rows.map(({ run, outcome, error }, i) => (
                <tr className="border-b border-line" key={i}>
                  <td className="py-2 pr-3">
                    <details><summary>{run.clip.title}</summary><p>{label(run, outcome)}</p>
                      <p className="whitespace-pre-wrap">{outcome?.text ?? error}</p>
                    </details>
                  </td>
                  <td>{outcome ? `${outcome.actual_mode} · ${outcome.device}${outcome.fallback ? ` · ${outcome.fallback}` : ""}` : "Ошибка"}</td>
                  {[outcome?.load_ms, outcome?.vad_ms, outcome?.decode_ms, outcome?.total_ms, outcome?.stop_to_text_ms].map((v, j) =>
                    <td className="text-right whitespace-nowrap pl-2" key={j}>{v == null ? "—" : `${Math.round(v)} мс`}</td>
                  )}
                </tr>
              ))}</tbody>
            </table>
          </div>
          <p className="text-ink-3">* Для диктовки измеряется время от конца записи до готового текста. Прогон не вставляет текст в другие окна.</p>
          {logOpen && <textarea readOnly rows={14} className="w-full border border-line rounded p-2 font-mono text-xs" value={fullLog()} />}
        </section>
      )}
    </div>
  );
}
