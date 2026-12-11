import icon from "@/assets/dictee.svg";

interface DicteeIconProps {
  size?: number | string;
  width?: number | string;
  height?: number | string;
  className?: string;
}

export default function DicteeIcon({
  size = 24,
  width = size,
  height = size,
  className,
}: DicteeIconProps) {
  return (
    <img src={icon} alt="" width={width} height={height} className={className} />
  );
}
