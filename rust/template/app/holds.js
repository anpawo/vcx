// The tool calls VCX held while the Mac was saturated. Each leaves one hook message in the transcript once released
// (`claude-hooks hold` words it); they are added up beside the turn's counts instead of stacking up in the chat.

import { make } from '../dom.js';
import { sectionNodes } from './state.js';
import { spokenSeconds } from './work.js';

const HELD = /^(?:PreToolUse:(\S+) says: )?VCX held this for (\d+) s: (.+)$/;
const CPU = /^every core is busy \((\d+%) of the CPU\)$/;
const RAM = /^(\d+%) of the RAM is in use$/;

export function shortReason(reason) {
  const cpu = CPU.exec(reason), ram = RAM.exec(reason);
  if (cpu) return `CPU busy (${cpu[1]})`;
  return ram ? `RAM full (${ram[1]})` : reason;
}

// The hold a notice row tells of, or null.
export function holdOf(row) {
  const found = row.kind === 'notice' && row.items.length === 1 && HELD.exec(row.items[0].text || '');
  return found ? { tool: found[1] || 'Tool call', seconds: Number(found[2]), reason: shortReason(found[3]) } : null;
}

export const heldSeconds = holds => holds.reduce((sum, hold) => sum + hold.seconds, 0);

export function holdsFold(section, holds) {
  if (!holds.length) return null;
  const key = `holds:${section.id}`;
  let block = sectionNodes.get(key);
  if (!block) {
    block = make('div', 'holds');
    sectionNodes.set(key, block);
  }
  // A released hold is final: only new ones are added.
  for (const hold of holds.slice(block.childElementCount)) block.append(make('p', '', `${hold.tool} · ${spokenSeconds(hold.seconds)} · ${hold.reason}`));
  return { block, words: `${spokenSeconds(heldSeconds(holds))} held` };
}
