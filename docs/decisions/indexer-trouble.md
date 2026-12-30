Decision: Admins are alerted, as set up under Alerts, when an indexer has failed in every RSS sync
for 3 hours and at least 4 syncs, and when it answers again; several at once make one alert. It's
worked out from the syncs already kept. An indexer with nothing wanted to ask it for, or that
answered in part, hasn't failed. The alert holds indexers' names and nothing else.

Why: A tracker that changes its pages fails quietly, and the finding on Manage is seen only by
someone looking there. Most outages are shorter, and a server that was off hasn't seen one.
Reading it from the kept syncs means a restart neither repeats an alert nor forgets one. Why an
indexer failed is its own words, which needn't leave the server.

Date: 2026-12-30
