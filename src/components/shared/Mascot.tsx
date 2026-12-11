import React from "react";
import DicteeIcon from "../icons/DicteeIcon";

interface MascotProps {
  /** Height in px. */
  size: number;
  /** Wave once on arrival, or high-five (re-key it to play again). */
  animation?: "wave" | "slap" | null;
}

export const Mascot: React.FC<MascotProps> = ({ size, animation = null }) => (
  <span
    className={`block origin-[50%_90%] select-none ${animation === "wave" ? "animate-wave" : animation === "slap" ? "animate-slap" : ""}`}
  >
    <DicteeIcon size={size} />
  </span>
);
