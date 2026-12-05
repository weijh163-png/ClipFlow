const genericBankNotes = new Set(['转账', '银行转账', '跨行转账', '网银转账'])
const code = /\b(?=(?:[A-Z]*\d){6})[A-Z\d]{8,}\b/gi

function cleanPart(value: string) {
  return value
    .trim()
    .replace(/[（(]个体工商户[）)]/g, '（个体工商户）')
    .replace(/合同号\s*[A-Z\d]+(?:-[A-Z\d]+)*\s*[/／]\s*/gi, '')
    .replace(/\b(?:IBPS|BEPS)\.\d[^|｜]*/gi, '')
    .replace(/\s*冲正\s*\d+(?:\s*[/／]\s*[A-Z\d]+)?/gi, ' · 冲正')
    .replace(/^(?:\d{8,}(?:_\d+)*_?)(?=\p{Script=Han})/u, '')
    .replace(/(?<=\p{Script=Han})\s+[A-Z\d]{18}\s+(?=\p{Script=Han})/gu, ' · ')
    .replace(/(?<=[\p{Script=Han}）)])\s+(?=\d{8,}\b)/gu, ' · ')
    .replace(/(?:OBSS|BEPS|GIRO)\d+(?:GIRO\d+)?/gi, '')
    .replace(/(?<=\p{Script=Han})\d{8,}(?=\s|$)/gu, '')
    .replace(code, '')
    .replace(/(公积金管理中心)\s+(?=园区公积金征缴收款)/g, '$1 · ')
    .replace(/[\s\u3000]+/g, ' ')
    .trim()
}

export function bankBalanceSummary(counterparty: string, summary: string, bankSide: boolean) {
  const parts = summary.split(/[|｜]/).flatMap(part => cleanPart(part).split('·'))
  const notes = [...new Set(parts.map(part => part.trim()).filter(part =>
    /\p{L}/u.test(part) && !(bankSide && genericBankNotes.has(part))
  ))]
  if (!bankSide) {
    for (const [index, note] of notes.entries()) notes[index] = note.replace(/[-‐](?=\p{Script=Han})/gu, ' · ')
  }
  const party = cleanPart(counterparty).replace(/^\s*·\s*|\s*·\s*$/g, '')
  if (party && /\p{L}/u.test(party) && !notes.some(note => note.includes(party))) notes.unshift(party)
  return notes.join(' · ')
}
