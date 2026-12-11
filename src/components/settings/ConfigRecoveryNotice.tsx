import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import { commands, type ConfigRecovery } from "@/bindings";
import { notify } from "@/stores/noticeStore";
import { Button } from "../ui/Button";

export function ConfigRecoveryNotice({ status }: { status: ConfigRecovery }) {
  const { t } = useTranslation();
  async function useFactorySettings() {
    try {
      const folder = await open({ directory: true, multiple: false, title: t("configRecovery.chooseHistory") });
      if (folder === null) return;
      const result = await commands.startFactoryRecovery(folder);
      if (result.status === "error") throw new Error(result.error);
    } catch (error) {
      notify({ title: t("configRecovery.failed"), detail: String(error) });
    }
  }
  return (
    <section role="status" className="space-y-2 rounded-lg border border-line bg-wash p-4 text-sm">
      <h2 className="font-semibold">{t(`configRecovery.${status.mode}`)}</h2>
      <p className="break-all">{status.path}</p>
      <p>{status.reason}</p>
      {status.backup_error && <p>{status.backup_error}</p>}
      {status.history && <p className="break-all">{t("configRecovery.history", { path: status.history })}</p>}
      <p>{t("configRecovery.protected")}</p>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="secondary" onClick={async () => {
          const result = await commands.openRecoveryConfig();
          if (result.status === "error") notify({ title: t("configRecovery.failed"), detail: result.error });
        }}>{t("configRecovery.open")}</Button>
        <Button size="sm" variant="secondary" onClick={async () => {
          const result = await commands.openLogDir();
          if (result.status === "error") notify({ title: t("configRecovery.failed"), detail: result.error });
        }}>{t("configRecovery.logs")}</Button>
        <Button size="sm" variant="secondary" onClick={() => void commands.restartAfterConfigEdit()}>{t("configRecovery.restart")}</Button>
        {status.mode === "blocked" && (
          <Button size="sm" variant="secondary" onClick={() => void useFactorySettings()}>{t("configRecovery.factoryAction")}</Button>
        )}
      </div>
    </section>
  );
}
