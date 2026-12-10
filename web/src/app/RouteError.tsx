import { isRouteErrorResponse, Link, useRouteError } from 'react-router';
import { EmptyState } from '@/ui/EmptyState';

export function RouteError() {
  const error = useRouteError();
  const message = isRouteErrorResponse(error)
    ? `${error.status} ${error.statusText}`
    : error instanceof Error
      ? error.message
      : 'Unknown error';
  return (
    <EmptyState
      title="This page failed to load"
      code={message}
      action={<Link to="/">Back to the start</Link>}
    />
  );
}
