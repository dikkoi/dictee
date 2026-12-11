import idle from "../../../src-tauri/resources/tray_idle.png";
import recording from "../../../src-tauri/resources/tray_recording.png";
import transcribing from "../../../src-tauri/resources/tray_transcribing.png";

const icons = { idle, recording, transcribing };

export default function TrayIcon({
  state,
  size = 24,
}: {
  state: keyof typeof icons;
  size?: number;
}) {
  return <img src={icons[state]} width={size} height={size} alt="" />;
}
