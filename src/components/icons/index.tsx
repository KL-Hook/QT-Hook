import type { ComponentProps } from 'react';

export interface QTHookIconProps extends ComponentProps<'svg'> {
  title?: string;
}

// Logo
export function QTHook_Icon({ title, ...props }: QTHookIconProps) {
  return (
    <svg viewBox="0 0 322 221" fill="currentColor" aria-hidden={title ? undefined : true} role={title ? 'img' : undefined} {...props}>
      {title && <title>{title}</title>}
      <path d="M181 45L248 23L312 71L248 92V31L181 45ZM153 55L221 103V186L312 163L221 198L169 161L210 156H10L153 139V130L192 125H40L153 108V99L177 95H39L153 84V55Z" />
    </svg>
  );
}

