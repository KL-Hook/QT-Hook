export type ToolStatus = {
  id: string;
  name: string;
  version: string;
  description: Record<string, string>;
  homepage: string | null;
  supported: boolean;
  installed_version: string | null;
  running: boolean;
};

export type ToolSettings = {
  toggle: string;
  invert: string;
  pause: string;
  exit: string;
};
