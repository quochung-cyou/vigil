/**
 * An event's message as the site shows it: without a parenthetical on what is
 * not built yet ("(two-way audio: not implemented yet)", in recordings made
 * before vigil-robot dropped it). Every other word of the product's message
 * stays as it is. Pure.
 */
export function shownMessage(message: string): string {
  return message.replace(/\s*\([^()]*\bnot implemented yet\)/g, '');
}
