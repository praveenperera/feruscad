def median:
  if all(.[]; . == null) then null
  else sort | length as $n | (.[($n/2|floor)] + .[(($n-1)/2|floor)]) / 2 end;
def stats:
  {median_ms:(map(.ms)|median), min_ms:(map(.ms)|min), max_ms:(map(.ms)|max),
   p95_ms:(map(.ms)|sort|.[(length*0.95|ceil)-1]), peak_kib:(map(.rss_kib)|max),
   user_ms:(map(.user_ms)|median), system_ms:(map(.system_ms)|median),
   build_ms:(map(.build_ms)|median), verify_ms:(map(.verify_ms)|median)};
group_by(.case)
| if length != $cases then error("missing or extra cases") else . end
| map(
  .[0].case as $name |
  (if $name=="gear-edit" then 3*$count else $count end) as $n |
  group_by(.pair) | map(sort_by(.version)) |
  if map(.[0].pair)==[range(0;$n+1)] and
     all(.[]; map(.version)==["A","B"] and .[0].result==.[1].result and .[0].artifact==.[1].artifact) and
     (map(.[0].result) | unique | length == 1) and
     (map(.[0].artifact) | unique | length == 1)
  then .[1:] as $pairs |
    ($pairs | map(.[0].ms / .[1].ms)) as $ratios |
    {case:$name, pairs:$n, A:($pairs|map(.[0])|stats),
     B:($pairs|map(.[1])|stats), ratios:$ratios, median_ratio:($ratios|median)}
  else error("incomplete or unequal pair for \($name)") end)
