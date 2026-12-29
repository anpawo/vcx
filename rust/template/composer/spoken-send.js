// The order to send, said while dictating. Only as a sentence of its own: "envoie le mail à Paul" is a task, not an order.

const SEND = /(^|[.?!…,;:])\s*(?:(?:ok|okay|allez|vas-y|c'est bon|and|et)[\s,]+)?(?:envoie(?:[- ](?:le|la|les|ça))?|envoyez|send(?: (?:it|this|that))?)\s*[.!…]+(?=\s|$)/giu;
const JOINS = ',;:';

// Where the first such order stands in `text`, ending after `from`; the mark that ends the prompt before it stays.
export function spokenSend(text, from) {
  for (const match of text.replaceAll('’', "'").matchAll(SEND)) {
    const end = match.index + match[0].length;
    if (end > from) return { start: match.index + (JOINS.includes(match[1]) ? 0 : match[1].length), end };
  }
  return null;
}
