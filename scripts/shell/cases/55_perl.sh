# Perl as agents use it: edits over several lines, one-liners, core modules, files below /tmp, and commands that it runs.
printf 'fn old() {\n    1\n}\nfn keep() {}\n' > a.rs
perl -0pi -e 's/fn old\(\) \{\n    1\n\}\n//' a.rs && cat a.rs
printf 'a\r\nb\n' > mixed && perl -pi -e 's/a/x/' mixed && od -An -c mixed | tr -s ' '
perl -ne 'print if /keep/' a.rs
perl -lane 'print $F[1]' a.rs
printf '3\n1\n2\n' | perl -e 'print sort <>'
perl -MList::Util=sum,max -e 'print sum(1..4), " ", max(3, 9), "\n"'
perl -MJSON::PP -e 'print JSON::PP->new->canonical->encode({ b => [1, 2], a => "x" }), "\n"'
perl -MPOSIX=floor -MFile::Basename -MData::Dumper -e '$Data::Dumper::Terse = 1; print floor(2.7), basename("/a/b.c", ".c"), Dumper([1])'
perl -CS -Mutf8 -e 'print length("한글"), " ", scalar reverse("가나"), "\n"'
perl -MEncode -e 'print encode("UTF-8", decode("cp949", "\xc7\xd1\xb1\xdb")), "\n"'
perl -MDigest::SHA=sha256_hex -MMIME::Base64 -e 'print substr(sha256_hex("a"), 0, 8), " ", encode_base64("a/b")'
mkdir -p "/tmp/coy-perl-$$/한글" && echo in > "/tmp/coy-perl-$$/한글/파일"
perl -e 'open my $f, "<", $ARGV[0] or die "$!"; print <$f>; print -s $ARGV[0], "\n"' "/tmp/coy-perl-$$/한글/파일"
perl -MFile::Find -e 'find(sub { print "$_\n" if -f }, @ARGV)' "/tmp/coy-perl-$$"
rm -r "/tmp/coy-perl-$$"
perl -e 'print `printf %s a/b | tr / _`, "\n"; system("echo", "a  b"); system(q{echo "c  $((1+1))"}); print $? >> 8, "\n"; system("(exit 3)"); print $? >> 8, "\n"'
printf '#!/usr/bin/env perl\nprint "script @ARGV\\n"; exit 4;\n' > s.pl && chmod +x s.pl && ./s.pl a /api; echo $?
perl -e 'die "gone\n"'; echo $?
perl -we 'use strict; my %h = (a => 1); while (my ($k, $v) = each %h) { print "$k=$v\n" }'
# Names of days and months are English, whatever language Windows has, as in the shell's other programs.
perl -MPOSIX=strftime -e 'print strftime("%a %b\n", gmtime 0)'
env -u LC_ALL -u LANG perl -MPOSIX=strftime -e 'print strftime("%a %b\n", gmtime 0)'
