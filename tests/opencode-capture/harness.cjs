const assert = require('node:assert/strict');
const { digest } = require('../packaged-runtime.cjs');

function userText(request) {
  const content = request.body.messages.findLast((message) => message.role === 'user').content;
  return typeof content === 'string' ? content : content.filter((part) => part.type === 'text').map((part) => part.text).join('');
}

function extractionReply(provider, change) {
  return { get text() {
    const parsed = JSON.parse(userText(provider.requests.at(-1)));
    const selected = parsed.sources.find((source) => source.user_id === parsed.current_user_id);
    return JSON.stringify(change ? change(parsed) : proposal(parsed, selected));
  } };
}

function proposal(packet, source, text = source.text) {
  const unit = packet.bundles.find((bundle) => bundle.source_id === source.source_id).units[0];
  const span = unit.span;
  const quote = [...source.text].slice(span.start, span.end).join('');
  return { candidates: [{ statements: [{ text, citations: [{ source_id: source.source_id,
    content_hash: source.content_hash, span, quote }] }] }] };
}

function supportReply(provider) {
  return { get text() {
    const request = provider.requests.at(-1);
    const packet = JSON.parse(userText(request));
    assert.match(packet.evidence_packet_sha256, /^[a-f0-9]{64}$/);
    const messages = request.body.messages;
    const reviewIndex = messages.findLastIndex((message) => message.role === 'user');
    const matches = messages.slice(0, reviewIndex).flatMap((message, index) => {
      if (message.role !== 'user') return [];
      const text = userText({ body: { messages: [message] } });
      return digest(text) === packet.evidence_packet_sha256 ? [{ text, index }] : [];
    });
    assert.equal(matches.length, 1, 'support requires one exact prior evidence packet in this request');
    assert.equal(matches[0].index, messages.findIndex((message) => message.role === 'user'));
    const initial = JSON.parse(matches[0].text);
    const citations = packet.candidate.statements.flatMap((statement) => statement.citations);
    const owners = citations.map((citation) => {
      const sources = initial.sources.filter((source) => source.source_id === citation.source_id);
      assert.equal(sources.length, 1);
      const source = sources[0];
      assert.equal(source.content_hash, citation.content_hash);
      assert.ok(Number.isInteger(citation.span.start) && Number.isInteger(citation.span.end) &&
        citation.span.start >= 0 && citation.span.end > citation.span.start && citation.span.end <= [...source.text].length);
      assert.equal([...source.text].slice(citation.span.start, citation.span.end).join(''), citation.quote);
      return source.user_id;
    });
    const expected = { evidence_packet_sha256: digest(matches[0].text), persisted_body: packet.persisted_body,
      candidate: packet.candidate, citation_roles: packet.candidate.statements.flatMap((statement, statement_index) =>
        statement.citations.map((citation, citation_index) => ({ statement_index, citation_index,
          role: initial.sources.find((source) => source.source_id === citation.source_id).user_id === initial.current_user_id ? 'current' : 'prior' }))) };
    const witnessID = digest(JSON.stringify(expected));
    assert.deepEqual(packet, { ...expected, witness_id: witnessID });
    provider.support_history ??= [];
    provider.support_history.push({ request_index: provider.requests.length - 1,
      initial_packet_sha256: packet.evidence_packet_sha256, initial_message_index: matches[0].index,
      support_message_index: reviewIndex, source_count: initial.sources.length, citation_count: citations.length });
    const currentOnly = owners.every((owner) => owner === initial.current_user_id);
    const hasPriorSources = initial.sources.some((source) => source.user_id !== initial.current_user_id);
    return JSON.stringify({ memory: { status: 'accept' },
      statements: packet.candidate.statements.map((_, index) => ({ index, status: 'supported' })),
      continuity: hasPriorSources ? { status: currentOnly ? 'standalone' : 'supported', witness_id: witnessID } : { status: 'current' } });
  } };
}

module.exports = { extractionReply, supportReply, proposal };
