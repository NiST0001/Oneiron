export function structured<T>(text: string): T | undefined {
  try { return JSON.parse(text.replace(/^```(?:json)?\s*|\s*```$/g, '')) } catch { return undefined }
}
