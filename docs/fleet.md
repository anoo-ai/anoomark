# Fleet view

Each agent can show every other agent you list, with their printers, on
one page. Open `http://<agent>/fleet`, paste a token, and you see each site:
reachable or not, version, and each printer's state, problems, queue and
when it last printed. Sites and printers that need attention come first.
The page refreshes every 15 seconds while it is open.

```toml
site = "plant-7 dock"

[[fleet]]
url = "https://plant9.example:8443"
token_file = "C:/ProgramData/AnooMark/plant9.token"   # or token_env = "PLANT9_TOKEN"

[[fleet]]
url = "https://plant12.example:8443"
token_env = "PLANT12_TOKEN"
```

On each listed agent, create a user for the fleet view with only the
`audit` role: any user may read `GET /v1/site`, and that role cannot print
or approve. Put its token in `token_file`. Use `https://`: over plain HTTP the token crosses the network
unencrypted, and the agent warns about it at start-up.

The agent asks its peers in parallel when the page (or `GET /v1/fleet`)
asks, with a 5-second timeout each, so a dead site shows as unreachable
instead of slowing the page. Nothing is stored centrally and no cloud
service is involved; any agent can be the one you open.

## API

| Method | Path | Returns |
|---|---|---|
| GET | `/v1/site` | this agent: site, version, role, printers |
| GET | `/v1/fleet` | this agent and every `[[fleet]]` peer |
