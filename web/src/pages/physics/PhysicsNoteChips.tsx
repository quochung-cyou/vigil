import { useId } from 'react';
import { Icon } from '@/ui/icons/Icon';
import { parseNote } from './physicsNotes';
import styles from './PhysicsNoteChips.module.css';

/** What each simulated part solves, as icon chips; the full note opens on hover or focus. */
export function PhysicsNoteChips({ notes }: { notes: readonly string[] }) {
  const id = useId();
  return (
    <ul className={styles.chips} aria-label="What the simulation solves">
      {notes.map(parseNote).map((note, i) => (
        <li key={note.label} className={styles.item}>
          <button
            type="button"
            className={styles.chip}
            aria-describedby={note.detail ? `${id}-${i}` : undefined}
          >
            <Icon name={note.icon} size={15} />
            <span>{note.label}</span>
          </button>
          {note.detail ? (
            <span id={`${id}-${i}`} role="tooltip" className={styles.popover}>
              {note.detail}
            </span>
          ) : null}
        </li>
      ))}
    </ul>
  );
}
