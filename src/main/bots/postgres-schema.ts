import { createHash } from 'node:crypto'
import type { Client } from 'pg'

export const digest = (value: unknown) => createHash('sha256').update(JSON.stringify(value)).digest('hex')

export async function initializeCore(db: Client) {
  await db.query(`CREATE SCHEMA oneiron;
    CREATE TABLE oneiron.bots (id text PRIMARY KEY, organization_id text, status text, name text, description text,
      instructions text, model jsonb, tools jsonb, settings jsonb);
    CREATE TABLE oneiron.workspace_bindings (id text PRIMARY KEY, organization_id text, canonical_cwd text);
    CREATE TABLE oneiron.bot_workspace_bindings (bot_id text, workspace_binding_id text, position integer,
      PRIMARY KEY(bot_id,workspace_binding_id));
    CREATE TABLE oneiron.bot_conversations (bot_id text PRIMARY KEY, workspace_binding_id text, session_id text, session_path text)`)
}

export async function initializeCognition(db: Client) {
  await db.query(`CREATE SCHEMA oneiron_vector;
    CREATE EXTENSION vector SCHEMA oneiron_vector;
    GRANT USAGE ON SCHEMA oneiron_vector TO oneiron_cognition;
    SET ROLE oneiron_cognition;
    CREATE SCHEMA oneiron_cognition_memory;
    CREATE TABLE oneiron_cognition_memory.facts (id uuid PRIMARY KEY, organization_id text, bot_id text,
      workspace_binding_id text, content text, revision bigint, weight integer, confidence integer,
      embedding oneiron_vector.vector, model_binding text, dimensions integer)`)
}
