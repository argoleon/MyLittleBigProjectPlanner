-- L16-US01: an OAuth code and the tokens it starts keep the resource they
-- were asked for (RFC 8707), as an audience: the tenant as a whole, its REST
-- API or its MCP server (`domain::oauth::Audience`). The MCP server accepts
-- only tokens issued for it; the API records what an MCP token changes as
-- done through MCP.
--
-- Codes and tokens issued before named no audience: they stay `tenant`, so
-- an MCP client holding one must authorize again.

ALTER TABLE oauth_code
    ADD COLUMN audience text NOT NULL DEFAULT 'tenant' CHECK (audience IN ('tenant', 'api', 'mcp'));

ALTER TABLE oauth_refresh_token
    ADD COLUMN audience text NOT NULL DEFAULT 'tenant' CHECK (audience IN ('tenant', 'api', 'mcp'));

ALTER TABLE oauth_access_token
    ADD COLUMN audience text NOT NULL DEFAULT 'tenant' CHECK (audience IN ('tenant', 'api', 'mcp'));
