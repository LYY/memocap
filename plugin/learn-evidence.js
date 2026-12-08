import { realpathSync, statSync } from 'node:fs';
import { extname, isAbsolute, relative, sep } from 'node:path';
import { clean, identifier } from './capture/observed/value.js';
import { readFrame } from './capture/sources/read.js';

const secret = /-----BEGIN [^-]*PRIVATE KEY-----|\bbearer\s+\S+|\b(?:password|passwd|pwd|secret|token|api[_ -]?key|access[_ -]?key|client[_ -]?secret|credentials?)\b["']?\s*(?:[:=]|\bis\b)\s*\S+|(?:密码|密钥|令牌|凭据)\s*[:：=]\s*\S+|[a-z][a-z\d+.-]*:\/\/[^\s/@:]+:[^\s/@]+@|\b(?:eyJ[\w-]+\.[\w-]+\.[\w-]+|gh[pousr]_[\w]+|github_pat_[\w]+|(?:AKIA|ASIA)[A-Z0-9]{16}|sk-[\w-]{12,}|xox[baprs]-[\w-]+)\b/i;

export function screenedText(value, limit) {
  return typeof value === 'string' && value.length <= limit && value.isWellFormed() &&
    !Array.from(value).some((character) => character.codePointAt(0) < 32) &&
    !/[\p{Cc}\p{Cf}\u2028\u2029]/u.test(value) && !secret.test(value);
}

function markdownPath(path) {
  return screenedText(path, 4096) && isAbsolute(path) && ['.md', '.markdown'].includes(extname(path).toLowerCase());
}

function repositoryMarkdown(path, root) {
  if (!markdownPath(path) || typeof root !== 'string' || !isAbsolute(root)) return;
  try {
    const file = realpathSync(path);
    const within = relative(realpathSync(root), file);
    if (within && within !== '..' && !within.startsWith(`..${sep}`) && !isAbsolute(within) &&
        markdownPath(file) && statSync(file).isFile()) return file;
  } catch (error) {
    if (!(error instanceof Error) || typeof error.code !== 'string') throw error;
  }
}

function findEvidence(candidate, source, target) {
  if (source?.info.role === 'user' && candidate.source_path === undefined && source.parts.some((part) =>
    part.type === 'text' && !part.synthetic && !part.ignored && !part.metadata?.memocap && typeof part.text === 'string' &&
    (candidate.evidence_quote === undefined ? part.text.split(/\r?\n/).some((line) => line.trim() === candidate.content)
      : part.text.includes(candidate.evidence_quote)))) return {};

  if (source?.info.role !== 'assistant' || source.info.id !== candidate.source_message_id || !candidate.evidence_quote) return;
  for (const part of source.parts) {
    const state = part.state;
    if (part.type !== 'tool' || part.tool !== 'read' || part.synthetic || part.ignored || part.metadata?.memocap ||
        part.sessionID !== source.info.sessionID || part.messageID !== source.info.id || !identifier(part.id) ||
        !identifier(part.callID) || state?.status !== 'completed' || !Number.isSafeInteger(state.time?.end) ||
        state.time.end <= 0 || typeof state.output !== 'string' || !clean(part) || secret.test(state.output)) continue;
    if (candidate.source_part_id !== undefined && candidate.source_part_id !== part.id) continue;
    const outputWithoutReminder = state.output.replace(/(\n<\/content>)\n\n<system-reminder>\n[\s\S]*\n<\/system-reminder>$/, '$1');
    const frame = readFrame({ ...state, output: outputWithoutReminder });
    if (!frame?.text.includes(candidate.evidence_quote)) continue;
    const path = repositoryMarkdown(frame.locator, target.canonical_path);
    if (path && (candidate.source_path === undefined || candidate.source_path === path)) {
      return { source_path: path, source_part_id: part.id };
    }
  }
}

export function evidenceExists(candidate, source, target) {
  return findEvidence(candidate, source, target) !== undefined;
}

export function groundedCandidates(items, sources, target) {
  const candidates = [];
  for (const item of items) {
    const content = typeof item?.content === 'string' ? item.content.trim() : '';
    const sourceID = item?.source_message_id;
    const quote = item?.evidence_quote;
    if (sourceID !== undefined && !screenedText(sourceID, 128)) continue;
    if (quote !== undefined && (!screenedText(quote, 500) || !quote.trim())) continue;
    if (!content || !screenedText(content, 500) ||
        candidates.some((candidate) => candidate.content === content)) continue;
    for (let index = sources.length - 1; index >= 0; index--) {
      const source = sources[index];
      const id = source.info.id;
      if ((sourceID !== undefined && id !== sourceID) || !screenedText(id, 128)) continue;
      const evidence = findEvidence({ content, evidence_quote: quote, source_message_id: sourceID }, source, target);
      if (!evidence) continue;
      candidates.push({ index: candidates.length + 1, content, source_message_id: id,
        evidence_quote: quote ?? content, ...evidence, placement: target.repository_id });
      break;
    }
    if (candidates.length === 3) break;
  }
  return candidates;
}

export function makePreview(candidates, version, duplicates) {
  const entries = Object.freeze(candidates.map((candidate) => {
    const id = duplicates.get(candidate.content);
    return Object.freeze(id === undefined ? candidate : { ...candidate, duplicate_id: id });
  }));
  const rows = entries.map(({ index, content, source_message_id, evidence_quote, source_path, placement, duplicate_id }) =>
    `    ${index}. 内容 ${content}\n       证据 ${source_message_id}（${source_path ?? '用户原文'}）：${evidence_quote}\n       作用域 ${placement}` +
    (duplicate_id === undefined ? '' : `\n       该作用域已有完全相同的记忆 #${duplicate_id}`));
  return Object.freeze({ status: 'preview', candidates: entries, text: [
    `待保存的记忆（第 ${version} 版）`, '', ...rows, '',
    '请直接回复保存编号（例如 保存 1、3）、全部保存 或 取消学习。也可以直接说明要怎样修改，修改后需要重新确认。',
  ].join('\n') });
}

export function selection(text, candidates) {
  if (text === '全部保存') return candidates;
  const match = /^保存\s+([1-3](?:\s*[、,，]\s*[1-3]){0,2})$/u.exec(text ?? '');
  if (!match) return [];
  const indices = match[1].split(/[、,，]/u).map(Number);
  if (new Set(indices).size !== indices.length || indices.some((index) => index > candidates.length)) return [];
  return candidates.filter(({ index }) => indices.includes(index));
}
