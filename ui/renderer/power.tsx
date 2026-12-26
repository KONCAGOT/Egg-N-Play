import { useState } from 'preact/hooks';
import { api, run, store, tr } from './lib';
import { Confirm } from './ui';
import type { ServerView } from '../shared/api';

/** Starts, stops or restarts, and asks before anything that could lose progress. */
export function usePower() {
  const [stuck, setStuck] = useState<ServerView | null>(null), [force, setForce] = useState<ServerView | null>(null);
  const act = {
    start: (v: ServerView) => void run(() => api.start(v.id)),
    stop: (v: ServerView) => void run(async () => { if (!(await api.stop(v.id))) setStuck(v); }),
    restart: (v: ServerView) => void run(async () => { if (!(await api.restart(v.id))) setStuck(v); }),
    force: (v: ServerView) => setForce(v),
  };
  const dialogs = <>
    {stuck && store.servers.find((x) => x.id === stuck.id)?.state === 'stopping' && <Confirm title={tr.fill(tr.actions.stuckTitle, { name: stuck.name })} body={tr.actions.stuckBody} cancel={tr.actions.wait} action={tr.actions.force} danger onClose={() => setStuck(null)} onYes={() => void run(() => api.forceStop(stuck.id))} />}
    {force && <Confirm title={tr.fill(tr.actions.forceTitle, { name: force.name })} body={tr.actions.forceBody} action={tr.actions.force} danger onClose={() => setForce(null)} onYes={() => void run(() => api.forceStop(force.id))} />}
  </>;
  return { act, dialogs };
}
export const StateTag = (p: { v: ServerView }) => <span class={`state ${p.v.state}`}>{tr.state[p.v.state]}</span>;

