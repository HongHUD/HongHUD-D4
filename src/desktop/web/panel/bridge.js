'use strict';
/* OVERLAY_STATES */

/** @param {PanelCommand} message */
const send = message => window.ipc.postMessage(JSON.stringify(message));
