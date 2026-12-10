### Added

- Search by description on the server: with the local AI on, `/api/v1/ai/search` turns the
  description into a vector and answers with the 20 movies or series the person may see whose
  vectors lie nearest, with nothing sent anywhere and no hourly limit. Search memory works as
  before. An admin can hand search back to OpenRouter (Local AI, Search by description). The
  apps need no change: `/api/v1/ai` says AI is on, and the answer has the same shape.
