/**
 * A question answered with one tap: a row of large buttons, nothing chosen
 * until the person chooses (no silent default for a care decision).
 */
import styles from './Wizard.module.css';

export interface Choice<T> {
  value: T;
  label: string;
}

export function Choices<T extends string | boolean>({
  label,
  options,
  value,
  onChange,
  id,
}: {
  /** The question, as the group's accessible name. */
  label: string;
  options: readonly Choice<T>[];
  value: T | null;
  onChange: (value: T) => void;
  /** A stable name for tools (`data-choice`), so rewording the label breaks none. */
  id?: string;
}) {
  return (
    <div className={styles.choices} role="radiogroup" aria-label={label} data-choice={id}>
      {options.map((o) => (
        <button
          key={String(o.value)}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          className={styles.choice}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
