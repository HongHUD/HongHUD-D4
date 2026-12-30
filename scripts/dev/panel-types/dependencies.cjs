'use strict';
const path = require('node:path');
const ts = require('typescript');

// These are classic scripts sharing lexical scope. Even a reference in a
// deferred callback must point back in the manifest, so cycles cannot form.
function checkDependencies(files, config) {
  const program = ts.createProgram(config.fileNames, config.options);
  const checker = program.getTypeChecker();
  const order = new Map(files.map((file, index) => [path.resolve(file), index]));
  for (const [file, index] of order) {
    const source = program.getSourceFile(file);
    if (!source) throw Error('Untyped panel script: ' + file);
    function visit(node) {
      if (ts.isIdentifier(node)) {
        const symbol = ts.isShorthandPropertyAssignment(node.parent)
          ? checker.getShorthandAssignmentValueSymbol(node.parent)
          : checker.getSymbolAtLocation(node);
        for (const decl of symbol?.declarations ?? []) {
          const dependency = path.resolve(decl.getSourceFile().fileName);
          if (order.get(dependency) > index) {
            const {line} = source.getLineAndCharacterOfPosition(node.getStart());
            throw Error(path.basename(file) + ':' + (line + 1) + ' uses ' + node.text +
              ' from a later panel script: ' + path.basename(dependency));
          }
        }
      }
      ts.forEachChild(node, visit);
    }
    visit(source);
  }
}

module.exports = {checkDependencies};
