'use strict';
const vm = require('node:vm');
const {panelScript} = require('../../scripts/dev/panel-source.cjs');

// WebView's public callbacks are installed by the production entry point. Return
// selected lexical bindings for unit tests without publishing them on window.
function mountPanel(context) {
  const scope = vm.createContext(context);
  vm.runInContext(panelScript(), scope, {filename:'panel.bundle.js'});
  return Object.assign(context, vm.runInContext(
    '({catalogs, equipment, guideModel, guidance, reader, session, skillView, talisman})', scope));
}

// Optional local browser checks use an installed Chromium when requested.
function launchPanelBrowser() {
  return require('playwright-core').chromium.launch({
    headless: true,
    executablePath: process.env.D4_PANEL_CHROMIUM || undefined,
  });
}

module.exports = {mountPanel, panelScript, launchPanelBrowser};
