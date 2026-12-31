# Arguments that begin with a slash and are no paths: patterns, scripts of sed and awk, separators, routes.
printf 'get /api/v1/users\nget /c/d\nstart\nmid\nend\n' > routes.txt
grep -n /api/v1 routes.txt
grep -c -e /c/ routes.txt
grep -rl "/api/v1" .
sed '/mid/d' routes.txt
sed -n '/start/,/end/p' routes.txt
sed '/c/d' routes.txt
sed -e /api/d -e /mid/d routes.txt
awk '/mid/' routes.txt
awk '/start/,/end/ { print NR }' routes.txt
awk -F/ '{ print $2 }' routes.txt | head -2
awk -v route=/api/v1 'index($0, route) { print route }' routes.txt
echo a/b/c | cut -d/ -f2-
echo a/b/c | tr / _
echo a/b/c | tr -d /
printf 'a\nb\n' | paste -sd/ -
basename /api/v1/users
dirname /api/v1/users
env printf '%s\n' /api/v1
expr /a/b : '/a/\(.*\)'
printf '1/2\n1/1\n' | sort -t/ -k2
LC_ALL=C grep -c / routes.txt
env LC_ALL=C grep -c /api routes.txt
echo '{"r":"/api/v1"}' | jq -r --arg r /api/v1 'select(.r == $r).r'
date -d 2026-01-02 +/%Y/%m/%d
echo /api/v1 | xargs echo route
echo /api/v1 | xargs -I{} echo {}/x
