import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { commands, type StorageAction, type StorageFolder, type StorageKind, type StorageLocation } from "@/bindings";
import { notify } from "@/stores/noticeStore";
import { Button } from "../../ui/Button";
import { SettingContainer } from "../../ui/SettingContainer";
import { SettingsGroup } from "../../ui/SettingsGroup";

function StorageFolderSetting({ kind }: { kind: StorageKind }) {
  const { t } = useTranslation();
  const [folder, setFolder] = useState<StorageFolder>();
  const [busy, setBusy] = useState(false);
  const [target, setTarget] = useState<{ path: string | null }>();
  const title = t(`settings.storage.${kind}`);

  useEffect(() => {
    let active = true;
    void commands.getStorageFolder(kind).then((result) => {
      if (result.status === "error") throw new Error(result.error);
      if (active) setFolder(result.data);
    }).catch((error: unknown) => {
      if (active) {
        notify({
          title: t("settings.storage.failed"),
          detail: error instanceof Error ? error.message : String(error),
        });
      }
    });
    return () => { active = false; };
  }, [kind, t]);

  async function choose() {
    setBusy(true);
    try {
      const path = await open({ directory: true, multiple: false, title });
      if (path !== null && path !== folder?.active) setTarget({ path });
    } catch (error) {
      notify({ title: t("settings.storage.failed"), detail: String(error) });
    } finally {
      setBusy(false);
    }
  }

  async function change(action: StorageAction) {
    if (!folder || (action !== "cancel" && !target)) return;
    setBusy(true);
    try {
      const path = target?.path ?? null;
      let openExisting = false;
      if (kind === "history" && action !== "cancel") {
        const result = await commands.inspectHistoryFolder(path);
        if (result.status === "error") throw new Error(result.error);
        if (result.data && action === "transfer") {
          notify({ title: t("settings.storage.existingAtTarget") });
          return;
        }
        if (result.data) {
          if (!await ask(t("settings.storage.confirmHistory", { path: path ?? folder.default }), { title })) return;
          openExisting = true;
        }
      }
      const result = await commands.setStorageFolder(kind, path, action, openExisting);
      if (result.status === "error") throw new Error(result.error);
      setFolder(result.data);
      setTarget(undefined);
    } catch (error) {
      notify({
        title: t("settings.storage.failed"),
        detail: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusy(false);
    }
  }

  async function openFolder() {
    try {
      const result = await commands.openStorageFolder(kind);
      if (result.status === "error") throw new Error(result.error);
    } catch (error) {
      notify({
        title: t("settings.storage.openFailed"),
        detail: error instanceof Error ? error.message : String(error),
      });
    }
  }

  return (
    <SettingContainer
      title={title}
      description={t(`settings.storage.${kind}Description`)}
      grouped
      layout="stacked"
    >
      <div className="flex flex-wrap items-center gap-2">
        <span className="min-w-0 grow break-all text-sm text-ink-3" title={folder?.active}>
          {folder?.active}
        </span>
        <Button size="sm" variant="ghost" disabled={!folder}
          onClick={() => void openFolder()}>
          {t("settings.storage.open")}
        </Button>
        <Button size="sm" variant="secondary" disabled={!folder || busy}
          onClick={() => void choose()}>
          {t("settings.storage.choose")}
        </Button>
        <Button size="sm" variant="ghost" title={folder?.default}
          disabled={!folder || busy || (folder.pending ?? folder.active) === folder.default}
          onClick={() => setTarget({ path: null })}>
          {t("settings.storage.reset")}
        </Button>
      </div>
      {target && (
        <div className="mt-2 flex flex-wrap items-center gap-2 border-t border-line pt-2">
          <span className="w-full break-all text-sm">{target.path ?? folder?.default}</span>
          <Button size="sm" variant="secondary" disabled={busy} onClick={() => void change("use_folder")}>
            {t("settings.storage.use")}
          </Button>
          <Button size="sm" variant="secondary" disabled={busy} onClick={() => void change("transfer")}>
            {t("settings.storage.transfer")}
          </Button>
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => setTarget(undefined)}>
            {t("settings.storage.cancel")}
          </Button>
        </div>
      )}
      {folder?.pending && (
        <div className="mt-2 flex flex-wrap items-center gap-2 text-sm text-ink-3" role="status">
          <span className="min-w-0 grow break-all">
            {t("settings.storage.pending", { path: folder.pending })}
          </span>
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => void change("cancel")}>
            {t("settings.storage.cancel")}
          </Button>
        </div>
      )}
      {folder?.error && (
        <p className="mt-2 break-all text-sm text-error" role="status">
          {t("settings.storage.failed")} {folder.error}
        </p>
      )}
    </SettingContainer>
  );
}

function StorageLocations() {
  const { t } = useTranslation();
  const [locations, setLocations] = useState<StorageLocation[]>([]);

  useEffect(() => {
    let active = true;
    void commands.getStorageLocations().then((result) => {
      if (result.status === "error") throw new Error(result.error);
      if (active) setLocations(result.data);
    }).catch((error: unknown) => {
      if (active) notify({ title: t("settings.storage.failed"), detail: String(error) });
    });
    return () => { active = false; };
  }, [t]);

  async function show(location: StorageLocation) {
    try {
      const result = await commands.openStorageLocation(location.key, location.path);
      if (result.status === "error") throw new Error(result.error);
    } catch (error) {
      notify({ title: t("settings.storage.openFailed"), detail: String(error) });
    }
  }

  return locations.map((location) => (
    <div key={`${location.key}:${location.path}`} className="px-4 py-2">
      <div className="text-sm font-medium">{t(`settings.storage.locations.${location.key}`)}</div>
      <div className="flex items-center gap-2">
        <span className="min-w-0 grow break-all text-sm text-ink-3">{location.path}</span>
        <Button size="sm" variant="ghost" disabled={!location.available} onClick={() => void show(location)}>
          {t("settings.storage.open")}
        </Button>
      </div>
    </div>
  ));
}

export function StorageSettings() {
  const { t } = useTranslation();
  return (
    <SettingsGroup title={t("settings.storage.title")}>
      <StorageFolderSetting kind="models" />
      <StorageFolderSetting kind="history" />
      <StorageLocations />
    </SettingsGroup>
  );
}
