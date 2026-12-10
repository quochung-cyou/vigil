import { Link } from 'react-router';
import { CARE_HOME_PATH } from '@/app/paths';
import { EmptyState } from '@/ui/EmptyState';

export function NotFoundPage() {
  // data-page-ready: the page is up at once, as every page says for the probes and screenshots.
  return (
    <div data-page-ready="true">
      <EmptyState
        title="There is no page here"
        action={<Link to={CARE_HOME_PATH}>Back to the care home</Link>}
      >
        The link may be from an older version of the site.
      </EmptyState>
    </div>
  );
}
