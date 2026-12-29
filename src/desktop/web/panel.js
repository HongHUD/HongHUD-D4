const settingsPanel = createSettings(hint => {
  if (session.category === 'gear') {
    $('context-hint').textContent = !session.build || guideModel.items('gear').length ? hint : '';
  }
});
const targetCards = createTargetCards(
  () => ({guide:session.build, variant:session.variant(), index:session.variantIndex}),
  (item, guide, variant, card, icon) => equipment.itemCard(item, false, guide, variant, card, icon),
);

// Rust calls these named functions with WebView.evaluate_script. Keep private state
// inside its owning module and register every callback before requesting startup data.
Object.assign(globalThis, {
  loadCatalogs: catalogs.loadCatalogs,
  loadLanguagePack: catalogs.loadLanguagePack,
  setShelf: shelf.setShelf,
  historyList: shelf.historyList,
  removedGuide: shelf.removedGuide,
  updateBadge: shelf.updateBadge,
  articleLinks: importFlow.articleLinks,
  dismissOffer: importFlow.dismissOffer,
  feedback: importFlow.feedback,
  importDone: importFlow.importDone,
  offerError: importFlow.offerError,
  pasteGuide: importFlow.pasteGuide,
  previewGuide: importFlow.previewGuide,
  show: reader.show,
  selected: reader.selected,
  connecting: guidance.connecting,
  heroNotice: guidance.heroNotice,
  runtime: guidance.runtime,
  stopped: guidance.stopped,
  coreUpdated: equipment.coreUpdated,
  cacheTargetCards: targetCards.cacheTargetCards,
  diagnosticsSettings: settingsPanel.diagnosticsSettings,
  updateStatus: settingsPanel.updateStatus,
  bossSettings: bossClock.bossSettings,
  bossTick: bossClock.bossTick,
});
send({ready:true});
