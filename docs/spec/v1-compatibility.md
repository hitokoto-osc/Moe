# Public Moe v1 compatibility

The public listener serves three unauthenticated JSON routes. Its only data source is an immutable in-memory view. Reading statistics never contacts a peer, starts a database transaction or enqueues a command.

| GET | HTTP | code | data |
| --- | --- | --- | --- |
| `/` | 200 | 200 | Legacy donation, copyright, feedback and build fields. Build details describe the running Rust binary. |
| `/v1/ping` | 200 | 200 | `{}` |
| `/v1/statistic` before publication, after invalidation or after expiry | 200 | -1 | `{}` |
| `/v1/statistic` after a public round, even if all peers failed | 200 | 200 | Merged statistics |

Every response includes `code`, `message`, `data`, `request_id` and `ts`. The message is `ok` on success and `The Status Data is not found. Please try again later.` on a miss. The UUIDv4 matches the `X-Request-Id` header. The timestamp is the request's Unix time in milliseconds.

These routes retain `Server: Moe`, `Vary: Origin`, `Access-Control-Allow-Origin: *` and `Access-Control-Allow-Credentials: true`. Use anonymous browser requests. Browsers reject the wildcard for credentialed reads. OPTIONS returns 204 with no body and varies on Origin, Access-Control-Request-Method and Access-Control-Request-Headers. The historical advertised methods are GET, POST, PUT, PATCH, DELETE, HEAD and OPTIONS. Allowed headers are Origin, Content-Length, Content-Type, Accept and Cookie. The listener implements no mutation handlers. Control routes and credentials stay on the private listener.

## Round and publication

Every six seconds the collector reads active and draining nodes and requests HTTPS `/snapshot` with up to 32 concurrent operations. It skips missed ticks. Each peer has a one-second deadline including TLS and body download, a 512 KiB body limit, private CA and IP verification, and a pinned leaf. The [registry policy](service-discovery-protocol.md) excludes redirects, proxies and DNS. The same validated snapshot schema gates approval and polling.

A failed peer contributes only a down entry. All peers, including private ones, update independent [archive and status records](storage.md). Heartbeat health and weight do not change the sum. Only public peers enter the published view. With no eligible public nodes, reads miss. If the inventory cannot be read, the previous round retains its original 30-minute expiry. Changes to approved membership, credentials or visibility invalidate prior views. A round using a superseded registry revision cannot republish hidden peers.

The collector orders nodes by `node_id`. Each successful peer supplies its `server_id` in `children` and its complete `server_status` at the same index in `status.child_status`. Failures carry the registry name as `down_server[].id` and the first failure time as `start_timestamp` in Unix milliseconds, at database second precision. Add the three load positions independently and sum memory usage. Select the Hitokoto summary with the most recent `last_updated`, breaking ties by the first ordered peer. Sum totals, minute, hour, day and the 24 hourly slots for each series. Only `requests.all` includes the five minute slots. This is a live sum and may fall during outages. The cumulative ledger has a separate contract.

For an all-down round, `version` is the empty string and `down_server` contains all public nodes. The recorded Go response uses JSON null for `children`, `status.child_status`, `status.hitokoto.category` and `requests.hosts`. Numeric totals are zero and fixed arrays keep their lengths.

## Four intentional corrections

1. Merge every peer's hosts from the first response onward. Accept only v1.hitokoto.cn, international.v1.hitokoto.cn, api.a632079.me, api.hitokoto.cn, sslapi.hitokoto.cn and legacy.api.a632079.me. Never expose the private accounting bucket `other`.
2. Select the highest semantic version regardless of arrival order. Build metadata does not affect precedence.
3. Rebuild the failure set every round. A full recovery publishes `down_server: []` and clears the stored failure start and reason.
4. Set `data.last_updated` once at merge completion in Unix milliseconds. Repeated reads keep that value while the outer timestamp and request ID change.

## Regression evidence

[Inputs](../../tests/fixtures/fc4e981/inputs.json) and [HTTP recordings](../../tests/fixtures/fc4e981/responses.json) come from a Go 1.21.13 test harness at [fc4e981](https://github.com/hitokoto-osc/Moe/tree/fc4e981). The harness ran the original aggregation function and Fiber routes against an isolated cache with synthetic Taipei and Hong Kong peers. No production traffic or credentials were used.

Run `python -m unittest discover -s tests -v -k Collection` after building the binaries and examples. The test compares decoded JSON and legacy response headers across miss, online, single failure, all-down and recovery cases. It checks dynamic IDs and times separately, normalizes failure ordering, allows Rust build metadata and ignores transport date and byte length. The PostgreSQL runner repeats this test. Separate Rust tests cover host filtering, semantic precedence, cache expiration and historical receipt validation.
