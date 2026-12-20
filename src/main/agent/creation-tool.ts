import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import { CREATION_BATCH_OPERATIONS, CREATION_TOOL_NAME, CREATION_TOOL_OPERATIONS } from '../../shared/capabilities'
import type { CreationProject, ProjectEntry } from '../../shared/creation'
import type { PermissionRuntimeChannel } from '../../shared/desktop-protocol/policy-runtime'

type Operation = typeof CREATION_TOOL_OPERATIONS[number]
const reports: Partial<Record<Operation, string>> = {
  providers: 'providers', 'providers.models': 'modelCatalog', compare: 'comparison',
  'proxies.list': 'proxies', 'proxies.build': 'proxies', 'proxies.clear': 'proxies',
  'mix.analyze': 'analysis', 'frames.analyze': 'analysisFrames'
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

/** A report returns just its own payload. Only compare supplies paths to rendered PNGs. */
function toolResult(op: Operation, result: unknown, select?: Selection) {
  const reply = result as { entries?: ProjectEntry[]; project?: CreationProject; error?: string; notice?: string;
    canUndo?: boolean; canRedo?: boolean; nodeCanvases?: CreationProject['nodeCanvases']; nodeOutputs?: Record<string, string>; [key: string]: unknown }
  if (reply.error) throw new Error(reply.error)
  const report = reports[op]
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
  if (!select) return { ...info, ...items, ...(op === 'proxies.relink' && { proxies: reply.proxies }) }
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
      'entities.save {entity:{id?,name,folderId?,tags?,baseName?,customFields?,description?,values?,assetIds?,coverId?,voice?,variants?,links?}}; links are folder IDs (image, video:<sequenceId>, canvas:<canvasId>). Use entity: for the entity root or an existing folderLocations ID below it. Entity tags are independent of asset tags. customFields [{name,kind:text|longText|number|choice|color|image|video|audio,options?}] belong only to this entity and its variants. values map field names to values or media IDs. Variants have id?,name and look overrides. Saving creates independent media copies per explicit look; use the returned asset IDs for later edits. entities.remove {id}.',
      'sequences.save {sequence:{id?,name,width,height,fps,fpsDen,sampleRate,tracks?,coverId?}} replaces a full sequence. Omit tracks on creation for one video and one audio lane. Preserve existing IDs and links; set clip x,y,scale,rotation,opacity,volume,fadeIn,fadeOut here. render {sequenceId,file,start?,end?,width?,height?,fps?,fpsDen?,codec?,colorSpace?} exports original media locally, end exclusive, codec libx264/libx265/mpeg4/prores_ks, colorSpace default/bt709.',
      'timeline.edit {sequenceId,edits:[{op,args}]}. Use integer frames at fps/fpsDen. track.add {id?,kind:video|audio,index?,start?,name?} inserts at a zero-based index or appends. Video lanes accept images and video. Mix media clips and generation clips on either lane. Group clips.move or clips.copy {ids,delta?,trackId?} shifts by signed frames and optionally changes lanes; clips.remove {ids}. Use clip IDs; linked sound follows. Other timeline edits take trackId.',
      'track.set {name?,locked?,hidden?,muted?,solo?}; track.move {start}; track.remove {}. generation.add {trackId,id?,start?,duration?,snap?,director?,provider?,model?,modelSpec?,mode?,ratio?,resolution?,seed?,generateAudio?,options?,preview?} inserts on that lane. Use the generation ID in trackId for its track.set, marks, versions, compare, frames.capture, generate.prepare and track.resize {duration,scale?,snap?,head?}: head=true holds the end; scale=true retimes marks, snap=false keeps exact frames, otherwise use saved model durations or supply allowed seconds as an array.',
      'Media clips: clip.add {id?,name?,assetId,start?,duration?,offset?,speed?,speedKeys?}; clip.move {id,start}; clip.trim {id,start?,duration?,offset?,speed?,speedKeys?}; clip.split {id,at}; clip.unlink {id}; clip.remove {id}. Video soundtracks stay linked until unlinked.',
      'Precision edits use {trackId,clipId,delta} with signed frames. clip.ripple trims the end and shifts later clips; clip.roll moves the shared right cut; clip.slip shifts the source offset; clip.slide shifts the clip and trims both neighbors.',
      'AI marks use clip-local frames. Director={prompt,entities?,assetIds?,fields?}, entity refs={entityId,variantId?}. Video generation modes references|animatic: the latter submits a silent storyboard MP4, then explicit generation.director.animaticAssetIds and referenced entity media. Image prompts include entity images; video prompts include entity images, audio and video alongside manual selections. shot.set {id?,start,name?,...Director}; frame.set {id?,at,assetId,submit,...Director} (submit=false keeps the image preview-only). Audio generation modes music|tts|sfx: cue.set {id?,at,duration?,text,voice?,entity?,fields?}. shot.remove, frame.remove, cue.remove take {id}.',
      'version.select {assetId} chooses a result; version.convert {assetId?,id?,targetTrackId?,start?} transfers to a matching lane or creates one. start is an absolute sequence frame, defaulting to the AI start. Keeps the storyboard, versions and linked sound.',
      'providers {} checks local capabilities only. providers.models {provider:"jimeng-novel"|"kling"|"evolink"|"vidu"|"fal"|"runway"|"replicate"|"minimax"|"wan"|"pixverse"|"comfyui"|"minimax-cli"|"wan-cli"|"pixverse-cli"|"fal-cli"|"replicate-cli"|"evolink-cli"|"comfyui-cli",kind:"image"|"video",model?} returns CLI account models (network; pass model to describe one) or built-in routes or local ComfyUI API workflow filenames (use the exact returned ID). Set provider, model and matching modelSpec on the generation clip. Use only that route’s ratios, resolutions, durations, references, seedRange, generateAudio and options; check conflicts. EvoLink groups @image1, @video1, @audio1 by type.',
      'captions.import or captions.export {sequenceId,file} reads or writes SRT/VTT. Sequence.captions entries use {id,start,duration,text,size?,color?}.',
      'exchange.import / exchange.export {sequenceId,file} reads a new sequence or writes OTIO JSON. proxies.list, proxies.build {ids}, proxies.clear {ids}, proxies.relink {links:[{id,path}]}. Mix via clip.pan (-1 to 1), bass/treble in dB and denoise boolean.',
      'Clip speed is a signed multiplier; negative reverses, speedKeys [{at,speed}] use clip-local frames. offset is the earliest source boundary. Visual clip.grade {lift,gamma,gain,temperature,tint,curve,lutId?,shadows?,midtones?,highlights?} (lutId is a project Hald CLUT PNG; wheels are RGB offsets), mask {shape:ellipse|box,x,y,width,height,feather,invert}, key {color,similarity,blend} each take enabled; mask bounds normalized.',
      'compare {sequenceId,frame,trackId} compares AI video versions; replace trackId with compositionId for camera angles. Use one target and a zero-based integer sequence frame within it. comparison.items gives each ID, name and local full-size PNG file path or error, without image bytes or selection changes.',
      'frames.capture {sequenceId,frame,trackId?} saves a composited PNG and optionally places it as an AI video reference. frames.analyze {sequenceId,frame} returns a histogram; optional scopes:true adds waveform (Y vs image column) and vectorscope (Cr vs Cb) counts in row-major order from bottom left; add region:{x,y,width,height} in integer pixels and exclusive end for motion tracking. Clip blend: normal/screen/multiply, mask shape polygon uses normalized points [{x,y}].',
      'previews.rebuild {ids?} repairs local previews. mix.analyze {sequenceId} reports playback loudness. Sequence.bus {volume,limit,normalize}. Clip transition {kind:dissolve|pushLeft|pushRight|zoom,duration,enabled?} enters over lower layers.',
      'Sequence.compositions [{id,name,start,duration,angles:[{id,sequenceId,offset}],cuts:[{at,angleId}],audioId?}] nests local camera sequences. Cuts use part-local frames; audioId empty mutes, omitted follows picture, otherwise pins an angle.',
      'Save clip.animation via sequences.save: x, y, scale (positive factor), rotation (clockwise degrees), opacity or volume mapped to [{at,value,ease?:hold|linear|smooth}] using frame = local + offset + (animationShift ?? 0). clip.effects is an ordered list of {kind:brightness|contrast|saturation|grayscale|blur,value,enabled?,keys?}; keys use the same frame/value/ease format.',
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
