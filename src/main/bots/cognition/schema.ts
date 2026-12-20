import type { Client } from 'pg'

// Each bot owns its oneiron_cognition database. Only the current row is mutable;
// source text is shared by all changes referring to the same memory revision.
export async function initializeMind(db: Client) {
  await db.query(`
    CREATE SCHEMA personality;
    CREATE TABLE personality.state (revision bigint NOT NULL);
    INSERT INTO personality.state VALUES (0);
    CREATE TABLE personality.features (
      id uuid PRIMARY KEY, kind text, name text, context text, item jsonb NOT NULL,
      ordinal bigint GENERATED ALWAYS AS IDENTITY, UNIQUE(kind,name,context));
    CREATE TABLE personality.evidence (feature uuid REFERENCES personality.features ON DELETE CASCADE,
      fact text, PRIMARY KEY(feature,fact));
    CREATE INDEX evidence_fact ON personality.evidence(fact);
    CREATE TABLE personality.history (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
      feature uuid, at bigint, reason text, prior jsonb, result jsonb);
    CREATE INDEX history_at ON personality.history(at DESC,id DESC);
    CREATE INDEX history_feature ON personality.history(feature,at DESC,id DESC);
    CREATE TABLE personality.sources (fact text, revision bigint, content text, PRIMARY KEY(fact,revision));
    CREATE TABLE personality.citations (change_id bigint REFERENCES personality.history, fact text, revision bigint,
      PRIMARY KEY(change_id,fact), FOREIGN KEY(fact,revision) REFERENCES personality.sources);

    CREATE SCHEMA social;
    CREATE SEQUENCE social.person_id;
    CREATE TABLE social.people (id text PRIMARY KEY, name text NOT NULL, profile jsonb NOT NULL, mentioned bigint);
    INSERT INTO social.people VALUES ('self','','{"met":true}',NULL),('user','当前对话者','{"met":true}',NULL);
    CREATE INDEX people_recent ON social.people(mentioned DESC NULLS LAST);
    CREATE INDEX people_name ON social.people(lower(name));
    CREATE TABLE social.aliases (person text REFERENCES social.people, name text, PRIMARY KEY(person,name));
    CREATE INDEX alias_name ON social.aliases(lower(name));
    CREATE TABLE social.links (src text REFERENCES social.people, dst text REFERENCES social.people,
      detail jsonb NOT NULL, ordinal bigint GENERATED ALWAYS AS IDENTITY, PRIMARY KEY(src,dst));
    CREATE INDEX link_to ON social.links(dst);
    CREATE TABLE social.observations (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
      source jsonb UNIQUE, at bigint);
    CREATE TABLE social.events (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
      observation bigint REFERENCES social.observations, src text REFERENCES social.people,
      dst text REFERENCES social.people, detail text NOT NULL, relation jsonb);
    CREATE INDEX event_from ON social.events(src,id DESC);
    CREATE INDEX event_to ON social.events(dst,id DESC);
    CREATE TABLE oneiron_cognition_memory.workers (session text PRIMARY KEY, worker jsonb NOT NULL,
      ordinal bigint GENERATED ALWAYS AS IDENTITY)`)
}
