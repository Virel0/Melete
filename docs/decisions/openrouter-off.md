Decision: A secret removed through the web UI takes with it the settings of its service that can't be kept without it, which the catalogue lists for each secret (an OpenRouter model without the key, a download server host without its password), whatever else the save says of them. They're cleared only when the configuration wouldn't hold together with them, so a domain under the TLS-ALPN challenge stays when the deSEC token goes; only those saved through the web UI are cleared, so one set in .env still refuses the removal. The page says under Remove it which settings go too, and if the services can't then be set up, everything of that service is put back.

Why: Removing a key is how an admin turns a service off, and refusing it because a model or an address was still filled in left the service on, still sending to the outside service. The configuration's own rules stay as they are, and .env setups are read as before.

Date: 2026-12-17
