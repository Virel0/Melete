Decision: Melete measures how long each model takes on the server it runs on and keeps only the last measurement per model and task (`local_ai_timings`): reading a batch of titles for their vectors, and reading a search's description. The admin page shows it per item. Nothing is measured in a separate benchmark run; the numbers come from the work the server does anyway.

Why: The same model can be ten times faster on one CPU than another, so a figure from the project's own machines says little about a given server; one measured where it runs tells an admin whether search feels instant and how long the library will take. Keeping only the last one keeps the table to a row per model and task, and a server that gets busier shows it at the next run.

Date: 2026-12-10
