import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { commands, type StorageKind } from "@/bindings";
import { Button } from "../ui/Button";

export function StorageSetup() {
  const { t } = useTranslation();
  const [defaults, setDefaults] = useState<Record<StorageKind, string>>();
  const [paths, setPaths] = useState<Partial<Record<StorageKind, string>>>({});
  const [custom, setCustom] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  useEffect(() => {
    let active = true;
    void Promise.all([commands.getStorageFolder("models"), commands.getStorageFolder("history")])
      .then(([models, history]) => {
        if (models.status === "error") throw new Error(models.error);
        if (history.status === "error") throw new Error(history.error);
        if (active) setDefaults({ models: models.data.default, history: history.data.default });
      })
      .catch((error: unknown) => { if (active) setError(String(error)); });
    return () => { active = false; };
  }, []);

  async function choose(kind: StorageKind) {
    setBusy(true);
    setError(undefined);
    try {
      const path = await open({ directory: true, multiple: false, title: t(`settings.storage.${kind}`) });
      if (path !== null) setPaths((current) => ({ ...current, [kind]: path }));
    } catch (error) {
      setError(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function finish() {
    setBusy(true);
    setError(undefined);
    try {
      const history = custom ? paths.history ?? null : null;
      let openExisting = false;
      if (history !== null) {
        const result = await commands.inspectHistoryFolder(history);
        if (result.status === "error") throw new Error(result.error);
        if (result.data) {
          if (!await ask(t("settings.storage.confirmHistory", { path: history }))) {
            setBusy(false);
            return;
          }
          openExisting = true;
        }
      }
      const result = await commands.finishStorageSetup(custom ? paths.models ?? null : null, history, openExisting);
      if (result.status === "error") throw new Error(result.error);
    } catch (error) {
      setError(String(error));
      setBusy(false);
    }
  }

  return (
    <main className="mx-auto flex min-h-screen max-w-3xl flex-col justify-center gap-5 p-8">
      <h1 className="text-2xl font-semibold">{t("settings.storage.firstRun")}</h1>
      {(["models", "history"] as const).map((kind) => (
        <div key={kind} className="rounded-lg border border-line p-3">
          <div className="text-sm font-medium">{t(`settings.storage.${kind}`)}</div>
          <div className="mt-1 flex items-center gap-2">
            <span className="min-w-0 grow break-all text-sm text-ink-3">{paths[kind] ?? defaults?.[kind]}</span>
            {custom && (
              <Button variant="secondary" size="sm" disabled={busy} onClick={() => void choose(kind)}>
                {t("settings.storage.choose")}
              </Button>
            )}
          </div>
        </div>
      ))}
      {error && <p role="alert" className="text-sm text-error">{error}</p>}
      <div className="flex flex-wrap gap-2">
        {!custom && <Button variant="secondary" disabled={busy} onClick={() => setCustom(true)}>{t("settings.storage.customize")}</Button>}
        <Button disabled={busy || !defaults} onClick={() => void finish()}>
          {t(custom ? "settings.storage.continue" : "settings.storage.defaults")}
        </Button>
      </div>
    </main>
  );
}
