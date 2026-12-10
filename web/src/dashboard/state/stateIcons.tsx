/**
 * One pictogram per person state, drawn for this project on a 24×24 grid
 * (stroke glyphs, rendered by <StateIcon>). The Record type makes the set
 * exhaustive: a new PersonState in the contract fails the build until it
 * has an icon.
 */
import type { ReactNode } from 'react';
import type { PersonState } from '@/data/contract';

const bed = <path d="M2.5 19.5v-6h19v6M2.5 16.5h19" />;
const floor = <path d="M2.5 20.5h19" />;

export const STATE_ICONS: Record<PersonState, ReactNode> = {
  LyingInBed: (
    <>
      {bed}
      <circle cx="6.5" cy="10.5" r="2" />
      <path d="M9.5 13.5v-2.2h9.2a2.3 2.3 0 0 1 2.3 2.2" />
    </>
  ),
  SittingInBed: (
    <>
      {bed}
      <circle cx="7" cy="5.5" r="2" />
      <path d="M7.5 8.5 9 13.5h8" />
    </>
  ),
  SittingOnBedEdge: (
    <>
      <path d="M10.5 19.5v-6h11v6M10.5 16.5h11" />
      <circle cx="12" cy="5" r="2" />
      <path d="M12 8v5.5H8.5v6" />
    </>
  ),
  SittingInChair: (
    <>
      <path d="M6 4.5v15M6 13.5h11v6" />
      <circle cx="11" cy="5.5" r="2" />
      <path d="M10.5 8.5v5h5.5v5" />
    </>
  ),
  SittingInWheelchair: (
    <>
      <circle cx="10" cy="16" r="4.5" />
      <circle cx="10.5" cy="4.5" r="2" />
      <path d="M10 7.5v5h5.5l2 6.5" />
    </>
  ),
  Standing: (
    <>
      <circle cx="12" cy="4.5" r="2" />
      <path d="M12 7.5v7M12 14.5l-2 6M12 14.5l2 6M8.5 10.5h7" />
    </>
  ),
  WalkingWithAid: (
    <>
      <circle cx="9" cy="4.5" r="2" />
      <path d="M9 7.5 10 14l-2.5 6.5M10 14l2.5 6.5M9.5 10h5" />
      <path d="M15 9.5h4v11M15.5 9.5v11" />
    </>
  ),
  Walking: (
    <>
      <circle cx="12.5" cy="4.5" r="2" />
      <path d="m12 7.5 1 6.5-3.5 6.5M13 14l3 6.5M9 11.5l3.5-2 3 2.5" />
    </>
  ),
  Kneeling: (
    <>
      {floor}
      <circle cx="10" cy="5" r="2" />
      <path d="M10 8v6.5h5v6M10 14.5l-3 6M10 10.5l4 2" />
    </>
  ),
  SittingOnFloor: (
    <>
      {floor}
      <circle cx="8" cy="7" r="2" />
      <path d="M8 10v8h8.5M8 13l4.5 1.5" />
    </>
  ),
  LyingOnFloor: (
    <>
      {floor}
      <circle cx="5" cy="15.5" r="2" />
      <path d="M8 17h12M11 17l2.5-2.5" />
    </>
  ),
  OutOfView: (
    <>
      <path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z" />
      <circle cx="12" cy="12" r="2.5" />
      <path d="M4 20 20 4" />
    </>
  ),
  InBathroom: (
    <>
      <path d="M12 3.5s-5.5 6.2-5.5 10a5.5 5.5 0 0 0 11 0c0-3.8-5.5-10-5.5-10Z" />
      <path d="M9.5 14a2.5 2.5 0 0 0 2.5 2.5" />
    </>
  ),
  InCommonArea: (
    <>
      <circle cx="8" cy="7" r="2" />
      <circle cx="16" cy="7" r="2" />
      <path d="M4 18.5c.5-3.5 2-5.5 4-5.5s3.5 2 4 5.5M12 18.5c.5-3.5 2-5.5 4-5.5s3.5 2 4 5.5" />
    </>
  ),
};
