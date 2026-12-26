// Public surface for project asset operations. Internal modules import their dependencies directly.
export { type ItemProgress, reportItem, mediaBatch, original, isHaldLut, activeLutId } from './assets/common'
export { assetRoot, withCopies, type AssetRename, createDirectories, updatePaths, availableName, syncAssetTree, withAssetRenames } from './assets/files'
export { removeProjectMedia, deleteAssets, folderDeletion } from './assets/deletion'
export { importRendered, importAssets } from './assets/imports'
export { entityMedia } from './assets/references'
export { copyContents, transferAssets } from './assets/transfer'
export { adoptLegacyCopies, appendEntityCopies, ownEntityMedia } from './assets/entity-media'
export { updateTags, applyAssetEdit } from './assets/edits'
