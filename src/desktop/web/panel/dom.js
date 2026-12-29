// The script is mounted after the complete panel document. PanelControls is
// derived from that document during development type checks.
/**
 * @template {keyof PanelControls} Id
 * @param {Id} id
 * @returns {PanelControls[Id]}
 */
function $(id) {
  return /** @type {PanelControls[Id]} */ (document.getElementById(id));
}

/**
 * @template {keyof HTMLElementTagNameMap} Tag
 * @param {Tag} tag
 * @param {string} text
 * @param {string} [cls]
 */
function node(tag, text, cls) {
  const el = document.createElement(tag);
  el.textContent = text;
  if (cls) el.className = cls;
  return el;
}
