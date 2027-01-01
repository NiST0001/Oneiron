import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import { CREATION_BATCH_OPERATIONS, CREATION_TOOL_NAME, CREATION_TOOL_OPERATIONS } from '../../shared/capabilities'
import type { CreationProject, ProjectEntry } from '../../shared/creation'
import type { PermissionRuntimeChannel } from '../../shared/desktop-protocol/policy-runtime'

type Operation = typeof CREATION_TOOL_OPERATIONS[number]
const reports: Partial<Record<Operation, string | string[]>> = {
  'assets.duplicates': ['projectId', 'revision', 'duplicates', 'assets'],
  'assets.similar': ['projectId', 'revision', 'source', 'matches', 'skipped'],
  'assets.compare': ['projectId', 'revision', 'assets', 'similarity', 'similar'],
  'generate.preview': 'generationPreview', 'clip.thumbnails': 'thumbs',
  providers: 'providers', 'providers.models': 'modelCatalog', compare: 'comparison',
  'proxies.list': 'proxies', 'proxies.build': 'proxies', 'proxies.clear': 'proxies',
  'video.inspect': 'videoReport', 'video.prerender': 'videoReport', 'mix.analyze': 'analysis', 'frames.analyze': 'analysisFrames'
}
const collections = ['projects', 'assets', 'types', 'entities', 'sequences', 'jobs', 'nodeCanvases', 'nodeFolders', 'nodes'] as const
type Selection = { collection: typeof collections[number]; key: string }

function lookup(rows: { id: string; name?: string }[], { collection, key }: Selection) {
  const byId = rows.find(row => row.id === key)
  const matches = byId ? [byId] : rows.filter(row => row.name === key)
  if (!matches.length) throw new Error(`找不到 ${collection} 中的「${key}」`)
  if (matches.length > 1) throw new Error(`「${key}」重名，请指定 ID：${matches.map(row => row.id).join('、')}`)
  return matches
}

/** Reports omit the full project even when an edit also published a new revision. */
function toolResult(op: Operation, result: unknown, select?: Selection) {
  const reply = result as { entries?: ProjectEntry[]; project?: CreationProject; error?: string; notice?: string;
    canUndo?: boolean; canRedo?: boolean; nodeCanvases?: CreationProject['nodeCanvases']; nodeOutputs?: Record<string, string>; [key: string]: unknown }
  if (reply.error) throw new Error(reply.error)
  if ('report' in reply || 'nodeRun' in reply) return {
    projectId: reply.project?.id ?? reply.projectId, revision: reply.project?.revision ?? reply.revision,
    report: reply.report ?? reply.nodeRun, notice: reply.notice
  }
  const report = reports[op]
  if (Array.isArray(report)) return Object.fromEntries(report.map(key => [key, reply[key]]))
  if (report) return { [report]: reply[report] }
  const { project, notice, canUndo, canRedo } = reply
  if (!project || select?.collection === 'projects') {
    const entries = reply.entries?.map(({ id, name }) => ({ id, name }))
    return { entries: select ? lookup(entries ?? [], select) : entries, notice }
  }
  const { id, name, revision, types, entities, sequences } = project
  const assets = project.assets.map(({ thumbnail: _thumbnail, waveform: _waveform, waveforms: _waveforms, ...asset }) => asset)
  const jobs = project.jobs.map(({ id, createdAt, input, status, outputId, outputIds, nodeId, canvasId, quote, error }) =>
    ({ id, createdAt, input, status, outputId, outputIds, nodeId, canvasId, quote, error }))
  const { nodes, nodeFolders } = project
  const { nodeCanvases = project.nodeCanvases, nodeOutputs } = reply
  const items = { assets, types, entities, sequences, jobs, nodeCanvases, nodeFolders, nodes, nodeOutputs,
    entityTags: project.entityTags, entityTagColors: project.entityTagColors, folderLocations: project.folderLocations }
  const info = { id, name, revision, canUndo, canRedo, notice, directGeneration: reply.directGeneration, canvasId: reply.canvasId }
  if (op === 'text.create' || op === 'text.save' || op === 'text.replace') return { ...info, text: reply.text }
  if (op === 'assets.createFolder') return { ...info, createdFolder: reply.createdFolder }
  if (!select) return { ...info, ...items, assetTree: reply.assetTree, library: project.library, ...(op === 'proxies.relink' && { proxies: reply.proxies }) }
  const matches = lookup(items[select.collection] ?? [], select)
  if (select.collection !== 'nodes' && select.collection !== 'nodeCanvases') return { ...info, [select.collection]: matches }
  const canvas = select.collection === 'nodeCanvases'
  const key = matches[0].id
  const members = (nodes ?? []).filter(n => canvas ? (n.canvasId ?? 'default') === key : n.id === key)
  const ids = new Set(members.map(n => n.id))
  const related = jobs.filter(j => j.nodeId && ids.has(j.nodeId))
  const history = canvas ? undefined : [
    ...related.filter(j => j.status === 'done').reverse().flatMap(j =>
      (j.outputIds ?? (j.outputId ? [j.outputId] : assets.filter(a => a.jobId === j.id).map(a => a.id)))
        .map(assetId => ({ assetId, jobId: j.id, createdAt: j.createdAt }))),
    ...[...(members[0].audioOutputs ?? [])].reverse()
  ].sort((a, b) => b.createdAt - a.createdAt)
  return { ...info, nodes: members, jobs: related, history,
    nodeOutputs: Object.fromEntries(members.map(n => [n.id, nodeOutputs?.[n.id] ?? ''])),
    ...(canvas && { nodeCanvases: matches, nodeFolders: (nodeFolders ?? []).filter(f => (f.canvasId ?? 'default') === key) }) }
}

export function createCreationTool(call: NonNullable<PermissionRuntimeChannel['creation']>['call']) {
  return defineTool({
    name: CREATION_TOOL_NAME, label: '创作',
    promptSnippet: 'Edit authorized Oneiron projects, assets, entities and timelines; prepare drafts or directly submit images and videos with project permission',
    description: [
      'home lists projects granted to this session or bot. Resolve one with {op:"home",select:{collection:"projects",key:"雨停了"}}. open {projectId} reads one project; add select:{collection:"assets",key:"天空"} for one item. IDs win over exact names; ask which ID to use on duplicates.',
      'Pass operation fields in args. Except home and providers, include projectId and the latest revision (open needs only projectId). IDs are project-scoped. rename {name}; pack {file} exports a new .oneironpack with original media. Use absolute local file paths.',
      `batch {projectId,revision,edits:[{op,args}]} applies ordered edits as one undo step. Only ${CREATION_BATCH_OPERATIONS.join(', ')}; pass projectId and revision once, on the batch.`,
      'open select collections nodeCanvases (canvas with its graph), nodeFolders, nodes (includes ordered history and related jobs). nodeOutputs maps node IDs to effective asset IDs. Missing canvasId means default. nodes.switch {canvasId} requests a view change in a visible matching Nodes pane without editing. Always specify canvasId on add.',
      'nodes.edit {edits:[{op,id,...}]} is one ordered undo step. Supply unique string IDs. canvas.add {name,from?} optionally copies a canvas; canvas.rename {name}; canvas.remove deletes its nodes and history. add {kind:image|video|audio|folder,canvasId,x,y,name?,folderId?}; folders require a name. move {x,y,width?,height?} in canvas units (default 212x176); remove deletes a node and its history or lifts folder children.',
      'Use set {name?,folderId?,prompt?,settings?,assetId?,inputs?} after add. Empty folderId moves to root. settings replaces the full object (provider,model,modelSpec?,ratio?,resolution?,duration?,quality?,mode?,seed?,generateAudio?,options?,effort?). assetId pins same-kind media; empty string restores automatic output. connect/disconnect {id:target,from:source}; set inputs to the complete ordered upstream ID list to reorder. Same canvas, folders may differ.',
      'generate.prepare {nodeId} drafts one saved node. generate.submit {nodeId} runs one saved image/video node under the same directGeneration and fee rules as {input}; upstream outputs must exist. nodes.audio {nodeId,join?} locally extracts/mixes connected audio or concatenates with join:true.',
      'assets.import {paths,folderId?}; assets.update {ids,name?,folder?,tags?,folderId?,link?,unlink?}. folderId moves; link or unlink adds or removes a shared reference. Shared inputs: image, video:<sequenceId>, canvas:<canvasId> or folder:<existing path>. Results: output:image, output:video:<URL-encoded sequenceId>/<generation clipId>, output:node:<nodeId>. assets.relink {id,path} replaces a file; transfer {targetId,assetIds?,entityIds?,sequenceIds?,jobIds?} copies selections and dependencies to another granted project with new IDs. Use transfer {targetId,sequenceId,trackId} for one generation clip (trackId=clip ID) with its versions and linked sound.',
      'entities.save {entity:{id?,name,folderId?,tags?,baseName?,customFields?,description?,values?,assetIds?,coverId?,voice?,variants?,relations?,links?}}; relations are outgoing [{entityId,label,note?}] to other project entities, [] clears. links are folder IDs (image, video:<sequenceId>, canvas:<canvasId>). Use entity: for the entity root or an existing folderLocations ID below it. Entity tags are independent of asset tags. customFields [{name,kind:text|longText|number|choice|color|image|video|audio,options?}] belong only to this entity and its variants. values map field names to values or media IDs. Variants have id?,name and look overrides. variants:[] is allowed. An empty variant name uses @EntityName without a suffix. Saving creates independent media copies per explicit look; use the returned asset IDs for later edits. entities.remove {id}.',
      'sequences.save {sequence:{id?,name,width,height,fps,fpsDen,sampleRate,tracks?,coverId?}} replaces a full sequence. Omit tracks on creation for one video and one audio lane. Preserve existing IDs and links; set clip x,y,scale,rotation,opacity,volume,fadeIn,fadeOut here. render {sequenceId,file,start?,end?,width?,height?,fps?,fpsDen?,codec?,colorSpace?} exports original media locally, end exclusive, codec libx264/libx265/mpeg4/prores_ks/prores_4444/h264_nvenc/h264_qsv/h264_amf/h264_videotoolbox/gif/webp/wav/png_sequence (file is a new absolute directory for numbered transparent PNGs), bitrateKbps?, audioTrackId? for WAV, colorSpace default/bt709. render.batch {outputs:[render arguments]} exports sequentially, stopping at first error; earlier files remain. Both export operations wait for delivery but allow further edits. Reopen for the latest revision before editing.',
      'assets.search {query?,kinds?,tags?,folderId?,recursive?,sort?,descending?,offset?,limit?} accepts min/max Rating,Width,Height,Bytes,Duration,UpdatedAt (minRating etc). Sort by name/path/kind/tags/rating/updated/dimensions/size/duration. assets.inspect or assets.relations {assetId}; assets.unused {}. Read reports are under report.',
      'assets.organize {ids,rating:0..5} or {folderId,coverId} (empty clears). assets.versions {ids,groupName?,coverId?} groups 2+ assets; add groupId to edit or {groupId,ungroup:true}. assets.batchRename {names:[{id,name}],preview?:true} preview first, omit preview to commit. assets.move or assets.copy {ids,folderId,from?}; assets.createFolder {name,parent?}; folders.edit {id,action:rename|move,name?,parent?}. Use open.assetTree for folder IDs; root is "folder:".',
      'text.read, text.outline, text.references {assetId}; text.search {query,assetId?} exact single-line. text.create {name,folderId?,content?} Markdown. text.save {assetId,base,content}; text.replace {assetId,base,oldText,newText,all?} exact unique match unless all. Use report.hash from text.read as base.',
      'entities.batch {ids,folderId?,addTags?,removeTags?,patch?} or {edits:[{id,variantId?,patch?,folderId?,addTags?,removeTags?}]}. entities.removeFields {entityId,names:string[],variantId?,restore?}: specify variantId to remove fields and values ONLY from that look (empty string for legacy first look). restore:true shows excludedFields again. Omitting variantId deletes definitions and values across ALL looks. Media files stay. entities.fromAssets {assetIds,names?,tags?,folderId?,typeId?,variantName?} creates one per image. entities.variants {entityId,action:copy|rename|display|merge|reorder,variantId?,variantIds?,name?}. Rename accepts variantId:"" for the legacy first look. Merge creates a new look; reorder lists all. entities.inspect {ids?}; entities.relations {entityId}.',
      'jobs.search {query?,status?,provider?,model?,kind?,sequenceId?,trackId?,canvasId?,nodeId?,assetId?,offset?,limit?}; project.missing {}, project.dependencies {}, project.history {direction?:undo|redo,offset?,limit?} reads retained edits.',
      'generate.preview {nodeId} or {sequenceId,trackId,provider} plans locally. generate.attach {id,path} imports a result for a local audio draft or unknown/ready job. clip.thumbnails {sequenceId,trackId,clipId,count?,width?,height?} returns local PNG paths.',
      'entities.tags {tagAction:add|remove|rename|delete,tag,ids?,newTag?,tagColor?}; entities.link {id,folderId,enabled}. assets.delete {ids}, sequences.remove {sequenceId}, history.delete {id,assetId?} or {nodeId,assetId}: omit confirmed to preview. Confirm with user before confirmed:true. History deletion is permanent and removes node outputs; ordinary jobs keep files.',
      'project.validate checks missing dependencies; project.collect {file} packs to a new path. Optional assetIds,entityIds,sequenceIds,canvasIds,nodeIds,jobIds or sequenceId+trackId limit scope. assets.metadata {assetIds}; assets.contactSheet {assetIds,frames?,columns?,tileWidth?,tileHeight?}; assets.convert {assetId,format,width?,height?}; assets.extractAudio {assetId,audioStream?,format?} defaults WAV. Outputs accept folderId,name. assets.replace {id,path} retains ID.',
      'assets.graph {assetId,depth?,direction?:both|upstream|downstream}; assets.autoTag {ids,rules?,preview?} by kind,format,orientation,provider. entities.compare {ids} or {refs:[{entityId,variantId?}]}; entities.merge {targetId,sourceIds} moves looks to variants; entities.extract {text} parses 角色：名称：描述 lines or {assetIds} groups by filename; entities.consistency {ids?} checks structure and references.',
      'nodes.dependencies, nodes.layout, nodes.duplicate and nodes.template {action:export} accept nodeIds or canvasId. Layout accepts x,y,gapX,gapY; duplicate and template {action:instantiate,template,canvasId?,folderId?} accept x,y or dx,dy. nodes.run {nodeIds,join?} requires directGeneration, may upload and charge for MULTIPLE ready upstream nodes. Reuses outputs; check report.pending with generate.status and call again at latest revision to continue. Never resubmit uncertain jobs.',
      'ui.filter {kinds?,tags?,flat?,folderId?,query?}, ui.search {query,folderId?}, ui.graph {assetId|entityId,open?}, ui.play/ui.pause {sequenceId?}, ui.seek {frame,sequenceId?,clipId?}, ui.focus {canvasId?,nodeIds?} focuses nodes.',
      'Visible matching creation panes: ui.selection {} reads selections; ui.navigate {page:home|assets|entities|text|images|video|nodes}; ui.select {assetIds} or {entityId} or {canvasId?,nodeIds} or {sequenceId,clipId?}; ui.locate {folderId|assetId|entityId|nodeId|sequenceId,frame?}; ui.preview {assetId}; ui.compare {assetIds} displays 2+ images. These change the view only. previewRequested means requested, not yet displayed.',
      'Read-only asset checks: assets.duplicates {} returns duplicates.exact (byte-identical files) and duplicates.similar (visually similar images) as groups of IDs, plus assets [{id,name}]. assets.similar {assetId} returns source and matches [{id,name,similarity}]. assets.compare {assetIds:[id,id]} returns assets [{id,name}], similarity and a similar flag. Higher scores (0–100) mean closer visual matches. Review candidates before editing.',
      'video.inspect {sequenceId,mode,assetId?} returns videoReport. Modes: preflight (optional start/end/codec/audioTrackId), usage (project clip locations), cache, levels, beats, silence (thresholdDb?,minFrames?), sync (referenceId?,maxOffsetFrames?, positive offset delays target). Audio defaults to timeline mix. Times are integer frames.',
      'video.edit {sequenceId,action,...} supports markers.set {id?,at,name?,color?,note?}, markers.remove {id}, markers.beats {bpm,start?,end}, clips.splitAtMarkers {clipIds,markerIds?}, clips.replace {clipIds or fromAssetId,assetId,offset?}, clips.group/ungroup {clipIds}, clips.insert {at,trackId,assetId,duration,offset?} or {at,clipIds}, clips.closeGaps {trackId,start?}, clips.removeSilence {clipId,intervals:[{start,end}],clock?:source|local|timeline,padding?,ripple?}, audio.duck {clipId,voiceTrackId or ranges:[{start,end}],attack?,release?,db?} replaces volume automation.',
      'video.edit actions keyframes.set/remove/move/copy {clipId,property,at,value?,to?,targetClipId?,ease?,curve?} use visible local frames. keyframes.preset {clipId,preset,start?,end?,fromValue?,toValue?,ease?,curve?}: zoomIn/zoomOut/fadeIn/fadeOut/panLeft/panRight/volumeIn/volumeOut. Bezier ease uses curve:[x1,y1,x2,y2]. grade.rgbCurves channels r/g/b use space-separated x/y points, grade.hue in degrees. grade.hsl:[{range:reds|yellows|greens|cyans|blues|magentas,hue:-180..180,saturation:-1..1,lightness:-1..1}]. clip.voiceEnhance enables speech clarity.',
      'video.edit clips.copyAttributes {sourceClipId,clipIds,properties} copies transform, mix, fades or individual properties with animation. clips.setAttributes {clipIds,values} sets clip fields, null clears. audio.gain {clipIds,db} adjusts automation too. keyframes.preset and audio.duck also accept clipIds.',
      'video.edit motion.stabilize, motion.mask or motion.reframe {clipId,motion,region,shape?:box|ellipse,radius?,strength?,targetX?,targetY?} uses frames.analyze tracking; radius in frames, strength 0..1, reframe defaults to center. video.prerender {sequenceId,start,end} returns persistent local MP4 segment, end exclusive.',
      'timeline.edit {sequenceId,edits:[{op,args}]}. Use integer frames at fps/fpsDen. track.add {id?,kind:video|audio,index?,start?,name?} inserts at a zero-based index or appends. Video lanes accept images and video. Mix media clips and generation clips on either lane. Group clips.move or clips.copy {ids,delta?,trackId?} shifts by signed frames and optionally changes lanes; clips.remove {ids}. Use clip IDs; linked sound follows. Other timeline edits take trackId.',
      'track.set {name?,locked?,hidden?,muted?,solo?}; track.move {start}; track.remove {}. generation.add {trackId,id?,start?,duration?,snap?,director?,provider?,model?,modelSpec?,mode?,ratio?,resolution?,seed?,generateAudio?,options?,preview?} inserts on that lane. Use the generation ID in trackId for its track.set, marks, versions, compare, frames.capture, generate.prepare and track.resize {duration,scale?,snap?,head?}: head=true holds the end; scale=true retimes marks, snap=false keeps exact frames, otherwise use saved model durations or supply allowed seconds as an array.',
      'Media clips: clip.add {id?,name?,assetId,start?,duration?,offset?,speed?,speedKeys?}; clip.move {id,start}; clip.trim {id,start?,duration?,offset?,speed?,speedKeys?}; clip.split {id,at}; clip.unlink {id}; clip.remove {id}. Video soundtracks stay linked until unlinked.',
      'Precision edits use {trackId,clipId,delta} with signed frames. clip.ripple trims the end and shifts later clips; clip.roll moves the shared right cut; clip.slip shifts the source offset; clip.slide shifts the clip and trims both neighbors.',
      'AI marks use clip-local frames. Director={prompt,entities?,assetIds?,fields?}, entity refs={entityId,variantId?}. Video generation modes references|animatic: the latter submits a silent storyboard MP4, then explicit generation.director.animaticAssetIds and referenced entity media. Image prompts include entity images; video prompts include entity images, audio and video alongside manual selections. shot.set {id?,start,name?,...Director}; frame.set {id?,at,assetId,submit,...Director} (submit=false keeps the image preview-only). Audio generation modes music|tts|sfx: cue.set {id?,at,duration?,text,voice?,entity?,fields?}. shot.remove, frame.remove, cue.remove take {id}.',
      'version.select {assetId} chooses a result; version.convert {assetId?,id?,targetTrackId?,start?} transfers to a matching lane or creates one. start is an absolute sequence frame, defaulting to the AI start. Keeps the storyboard, versions and linked sound.',
      'providers {} checks local capabilities only. providers.models {provider:"jimeng-novel"|"kling"|"evolink"|"vidu"|"fal"|"runway"|"replicate"|"minimax"|"wan"|"pixverse"|"comfyui"|"minimax-cli"|"wan-cli"|"pixverse-cli"|"fal-cli"|"replicate-cli"|"evolink-cli"|"comfyui-cli",kind:"image"|"video",model?} returns CLI account models (network; pass model to describe one) or built-in routes or local ComfyUI API workflow filenames (use the exact returned ID). Set provider, model and matching modelSpec on the generation clip. Use only that route’s ratios, resolutions, durations, references, seedRange, generateAudio and options; check conflicts. EvoLink groups @image1, @video1, @audio1 by type.',
      'captions.import or captions.export {sequenceId,file} reads or writes SRT/VTT. Sequence.captions entries use {id,start,duration,text,size?,color?,highlightColor?,words?:[{at,text}]}. Use #RRGGBB highlightColor for progressive highlights; word frames relative to caption. captions.transcribe {sequenceId,model?,language?,replace?,remote?} uses configured STT or an explicit local FFmpeg Whisper model path. Appends unless replace:true. captions.synthesize {sequenceId,text,remote?} adds a WAV voiceover to the video library. Compatible servers require directGeneration and remote:true (upload and possible charges).',
      'exchange.import / exchange.export {sequenceId,file} reads a new sequence or writes OTIO JSON. proxies.list, proxies.build {ids}, proxies.clear {ids}, proxies.relink {links:[{id,path}]}. Mix via clip.pan (-1 to 1), bass/treble in dB and denoise boolean.',
      'Clip speed is a signed multiplier; negative reverses, speedKeys [{at,speed}] use clip-local frames. offset is the earliest source boundary. Visual clip.grade {lift,gamma,gain,temperature,tint,curve,lutId?,shadows?,midtones?,highlights?} (lutId is a project Hald CLUT PNG; wheels are RGB offsets), mask {shape:ellipse|box,x,y,width,height,feather,invert}, key {color,similarity,blend} each take enabled; mask bounds normalized.',
      'compare {sequenceId,frame,trackId} compares AI video versions; replace trackId with compositionId for camera angles. Use one target and a zero-based integer sequence frame within it. comparison.items gives each ID, name and local full-size PNG file path or error, without image bytes or selection changes.',
      'frames.capture {sequenceId,frame,trackId?} saves a composited PNG and optionally places it as an AI video reference. frames.analyze {sequenceId,frame} returns a histogram; optional scopes:true adds waveform (Y vs image column) and vectorscope (Cr vs Cb) counts in row-major order from bottom left; add region:{x,y,width,height} in integer pixels and exclusive end for motion tracking. Clip blend: normal/screen/multiply, mask shape polygon uses normalized points [{x,y}].',
      'previews.rebuild {ids?} repairs local previews. mix.analyze {sequenceId} reports playback loudness. Sequence.bus {volume,limit,normalize}. Clip transition {kind:dissolve|pushLeft|pushRight|zoom,duration,enabled?} enters over lower layers.',
      'Sequence.compositions [{id,name,start,duration,angles:[{id,sequenceId,offset}],cuts:[{at,angleId}],audioId?}] nests local camera sequences. Cuts use part-local frames; audioId empty mutes, omitted follows picture, otherwise pins an angle.',
      'Save clip.animation via sequences.save: x, y, scale (positive factor), rotation (clockwise degrees), opacity or volume mapped to [{at,value,ease?:hold|linear|smooth|bezier,curve?}] using frame = local + offset + (animationShift ?? 0). clip.effects is an ordered list of {kind:brightness|contrast|saturation|grayscale|blur,value,enabled?,keys?}; keys use the same frame/value/ease format.',
      'generate.prepare {inputs:[{kind:image|video|audio,provider:visual provider from providers.models or local,prompt,assetIds,entities?,model?,quality?,ratio?,resolution?,duration?,mode?,voice?,effort?,seed?,generateAudio?,options?}]} creates local drafts only. Use @名称·变体 and explicit entity refs to resolve names. jimeng-novel and kling (CLI; use exact Kling command:model from catalog), and evolink (API): choose a model, ratio/resolution, integer video seconds, optional generateAudio. Image effort is jimeng-novel only. EvoLink: pass the exact model ID; quality and resolution are independent, options is a map of catalog keys to listed string values. A Midjourney job can return multiple images. Audio: local drafts only.',
      'Use one input per saved generation clip: {sequenceId,trackId,kind:video|audio,provider,prompt:"",assetIds:[]}. Use the saved video provider (default jimeng-novel), local for audio. Cuts guide one generation. generate.status {ids} checks submitted/unknown jobs and may contact the provider. open returns directGeneration for this caller. Only when true, generate.submit {input} immediately uploads references and submits ONE image or video for possible charges without editor confirmation. Use one input object in the same format as generate.prepare (including saved video clips). Use generate.prepare for drafts or audio. Check the returned job status; never resubmit an uncertain request.'
    ].join('\n'),
    parameters: Type.Object({
      op: Type.Enum(CREATION_TOOL_OPERATIONS, { type: 'string' }),
      args: Type.Optional(Type.Record(Type.String(), Type.Unknown())),
      select: Type.Optional(Type.Object({
        collection: Type.Enum(collections, { type: 'string' }),
        key: Type.String({ description: 'Exact name or ID; jobs use an ID.' })
      }))
    }, { additionalProperties: false }),
    async execute(id, { op, args = {}, select }, signal) {
      signal?.throwIfAborted()
      if (select) {
        const read = select.collection === 'projects' ? 'home' : 'open'
        if (op !== read) throw new Error(`请用 ${read} 查询 ${select.collection}`)
      }
      if (op === 'batch' && (!Array.isArray(args.edits) || !args.edits.length || args.edits.some(edit => !CREATION_BATCH_OPERATIONS.includes(edit?.op)))) {
        throw new Error(`批量编辑仅支持：${CREATION_BATCH_OPERATIONS.join('、')}`)
      }
      const result = await call(id, { op, args })
      return { content: [{ type: 'text' as const, text: JSON.stringify(toolResult(op, result, select)) }], details: { op } }
    }
  })
}
