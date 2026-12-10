import type { ButtonHTMLAttributes } from 'react';
import { Icon } from './icons/Icon';
import type { IconName } from './icons/glyphs';
import { Tooltip } from './Tooltip';
import styles from './IconButton.module.css';

export interface IconButtonProps extends Omit<
  ButtonHTMLAttributes<HTMLButtonElement>,
  'children' | 'aria-label'
> {
  icon: IconName;
  /** Accessible name, also shown as the tooltip. */
  label: string;
  /** Toggle buttons: whether the option is on. */
  pressed?: boolean;
  size?: 'sm' | 'md' | 'lg';
  variant?: 'ghost' | 'solid';
  tooltip?: boolean;
  tooltipPlacement?: 'top' | 'bottom' | 'left' | 'right';
}

const ICON_SIZE = { sm: 16, md: 18, lg: 22 } as const;

export function IconButton({
  icon,
  label,
  pressed,
  size = 'md',
  variant = 'ghost',
  tooltip = true,
  tooltipPlacement = 'top',
  className,
  type = 'button',
  ...rest
}: IconButtonProps) {
  const button = (
    <button
      {...rest}
      type={type}
      aria-label={label}
      aria-pressed={pressed}
      className={[styles.button, styles[size], styles[variant], className]
        .filter(Boolean)
        .join(' ')}
    >
      <Icon name={icon} size={ICON_SIZE[size]} />
    </button>
  );
  return tooltip ? (
    <Tooltip content={label} placement={tooltipPlacement}>
      {button}
    </Tooltip>
  ) : (
    button
  );
}
