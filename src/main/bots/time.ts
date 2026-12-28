// Model-facing time only. Window ordering and stored evidence use the original timestamps.
export function localTime(date = new Date(), seconds = false) {
  const clock = date.toTimeString().slice(0, seconds ? 8 : 5)
  return `${date.getFullYear()}年${date.getMonth() + 1}月${date.getDate()}日 星期${'日一二三四五六'[date.getDay()]} ${clock}`
}

export function dialogueTime(lines: unknown[]) {
  return lines.map(line => line && typeof line === 'object' && 'time' in line && typeof line.time === 'number'
    ? { ...line, time: localTime(new Date(line.time)) } : line)
}
