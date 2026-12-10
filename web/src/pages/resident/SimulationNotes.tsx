/**
 * What is simulated, scripted or product output in this day, as one chip
 * (visual audit, Day: collapse the note chips into one). Every note opens
 * on hover or focus; the page itself carries no paragraphs.
 */
import { useId } from 'react';
import { Icon } from '@/ui/icons/Icon';
import { parseNote } from '../physics/physicsNotes';
import styles from './SimulationNotes.module.css';

export function SimulationNotes({ notes }: { notes: readonly string[] }) {
  const id = useId();
  if (!notes.length) return null;
  return (
    <div className={styles.notes}>
      <button type="button" className={styles.notesChip} aria-describedby={id}>
        <Icon name="info" size={15} />
        <span>What is simulated</span>
        <span className={styles.notesCount}>{notes.length}</span>
      </button>
      <ul id={id} role="tooltip" className={styles.notesPopover}>
        {notes.map(parseNote).map((n) => (
          <li key={n.label}>
            <strong>{n.label}</strong>
            {n.detail ? <span>{n.detail}</span> : null}
          </li>
        ))}
      </ul>
    </div>
  );
}
