import { tr } from './lib';
import type { TaskInfo } from '../shared/api';
export function Progress(p: { t: TaskInfo }) {
  const g = p.t.progress, known = !!g.total && g.done !== undefined, bytes = g.stage !== 'extracting' && g.stage !== 'extractingJava' && g.stage !== 'restoring';
  return <><div class={`progress ${known ? '' : 'wait'}`} role="progressbar" aria-valuenow={known ? Math.round((g.done! / g.total!) * 100) : undefined}><i style={{ width: known ? `${Math.min(100, (g.done! / g.total!) * 100)}%` : undefined }} /></div>
    <small>{(tr.stages as Record<string, string>)[g.stage] ?? tr.stages.preparing}{g.note ? ` ${g.note}` : ''}{known ? (bytes ? ` (${tr.of(tr.size(g.done!), tr.size(g.total!))})` : ` (${Math.round((g.done! / g.total!) * 100)}%)`) : ''}</small></>;
}
