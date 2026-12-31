SELECT json_group_array(json_array(label,hex(payload)))
FROM (SELECT label,payload FROM fixture_extension ORDER BY label);
