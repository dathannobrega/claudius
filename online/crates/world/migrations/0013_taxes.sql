-- The taxes are the sixth of the first steps (`choice::step` in src/goals), and the fort becomes the seventh

-- People whose taxes are collected, in percent, in the last report
alter table goal_cities add column taxed integer not null default 0;

-- Who had got every step is not told to collect taxes if he does it already: the next report says so
update goal_cities set waits_for_report = waits_for_report or (steps & 64) <> 0,
    steps = (steps & 63) | ((steps & 64) << 1);
update goal_requests set step = 7 where step = 6;
