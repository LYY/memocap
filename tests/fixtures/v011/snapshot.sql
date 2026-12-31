SELECT json_object(
  'ddl', json((SELECT json_group_array(json_array(type,name,tbl_name,sql))
          FROM (SELECT type,name,tbl_name,sql FROM sqlite_schema ORDER BY type,name))),
  'version', json((SELECT json_group_array(json_array(singleton,major,minor)) FROM schema_metadata)),
  'memories', json((SELECT json_group_array(json_array(id,content,kind,tags,created_at,updated_at,
                      scope,topic_key,placement_kind,repository_id,domain_id,organized_at))
               FROM (SELECT * FROM memories ORDER BY id))),
  'domains', json((SELECT json_group_array(json_array(domain_id,created_at))
              FROM (SELECT * FROM domains ORDER BY domain_id))),
  'attachments', json((SELECT json_group_array(json_array(repository_id,domain_id,position))
                  FROM (SELECT * FROM repository_domain_attachments ORDER BY repository_id,position))),
  'provenance', json((SELECT json_group_array(json_array(memory_id,source_memory_id,source_placement_kind,
                        source_repository_id,source_domain_id,action,operation_id,created_at,applicability_note))
                 FROM (SELECT * FROM memory_provenance ORDER BY memory_id))),
  'ledger', json((SELECT json_group_array(json_array(operation_id,repository_id,request_fingerprint,
                    mutation,result_json,created_at))
             FROM (SELECT * FROM operation_ledger ORDER BY operation_id))),
  'activity', json((SELECT json_group_array(json_array(sequence,operation_id,phase,category,
                      started_at_ms,recorded_at,hex(CAST(event_json AS BLOB))))
               FROM (SELECT * FROM activity_events ORDER BY sequence))),
  'identities', json((SELECT json_group_array(json_array(repository_id,display_name,name_source,origin,
                        normalized_remote,recorded_at))
                 FROM (SELECT * FROM repository_identities ORDER BY repository_id))),
  'locations', json((SELECT json_group_array(json_array(repository_id,canonical_path,observed_at,source))
                FROM (SELECT * FROM repository_locations ORDER BY repository_id,canonical_path))),
  'legacy_hints', json((SELECT json_group_array(json_array(repository_id,display_name,canonical_path,
                          identity_source,last_seen,last_seen_ms))
                   FROM (SELECT * FROM repository_metadata ORDER BY repository_id))),
  'fts_trial', json((SELECT json_group_array(rowid) FROM
                (SELECT rowid FROM memories_fts WHERE memories_fts MATCH '"trial-credit"' ORDER BY rowid))),
  'fts_pending', json((SELECT json_group_array(rowid) FROM
                  (SELECT rowid FROM memories_fts WHERE memories_fts MATCH 'CreditPending' ORDER BY rowid))),
  'fts_alias', json((SELECT json_group_array(rowid) FROM
                 (SELECT rowid FROM memories_fts WHERE memories_fts MATCH '试用券' ORDER BY rowid))),
  'integrity', (SELECT integrity_check FROM pragma_integrity_check),
  'foreign_key_violations', (SELECT count(*) FROM pragma_foreign_key_check)
);
