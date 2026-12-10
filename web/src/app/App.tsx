import { RouterProvider } from 'react-router';
import { useFeedBootstrap } from './useFeedBootstrap';
import { useDayClockLoop } from './useDayClockLoop';
import { usePlaybackLoop } from './usePlaybackLoop';
import { router } from './routes';

export function App() {
  useFeedBootstrap();
  usePlaybackLoop();
  useDayClockLoop();
  return <RouterProvider router={router} />;
}
