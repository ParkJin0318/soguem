#!/usr/bin/perl
use strict;
use warnings;
use utf8;
use JSON::PP;
use IO::Socket::UNIX;

my ($folder) = $0 =~ m{^(.*)/[^/]+$};
utf8::decode($_) for @ARGV;
my %given = @ARGV[0 .. 5];
my $codec = JSON::PP->new->utf8->canonical;

sub note {
    my ($name, $line) = @_;
    open(my $out, ">>", "$folder/$name") or die $!;
    print $out "$line\n";
    close($out);
}

note("pids", $$);
note("starts", $codec->encode(\@ARGV));
$| = 1;
print "llama 가짜 서버\n";
if (-e "$folder/broken") {
    print STDERR "error: failed to load model '$given{-m}'\n";
    exit 1;
}

my $listener = IO::Socket::UNIX->new(Local => $given{"--host"}, Listen => 64) or die "listen: $!";
my $loading = -e "$folder/stuck" ? 10_000 : 2;

sub answer {
    my ($path, $body) = @_;
    return $loading-- > 0 ? (503, { error => "Loading model" }) : (200, { status => "ok" }) if $path eq "/health";
    note("calls", $codec->encode({ path => $path, body => $body }));
    if ($path eq "/tokenize") {
        return (200, { tokens => [2, 1] }) if $body->{add_special};
        return (200, { tokens => [map { ord } split //, $body->{content}] });
    }
    return (200, { content => join("", map { chr } @{ $body->{tokens} }) }) if $path eq "/detokenize";
    if ($path eq "/v1/embeddings") {
        my $dim = -e "$folder/narrow" ? 3 : 768;
        my $at = 0;
        my @rows = map {
            my @vector = (0) x $dim;
            $vector[0] = 3;
            $vector[1] = 4 * ($_->[1] % 2 ? 1 : -1);
            $vector[2] = scalar(@$_) / 1000;
            +{ index => $at++, embedding => \@vector };
        } @{ $body->{input} };
        return (200, { data => [reverse @rows] });
    }
    if ($path eq "/v1/rerank") {
        my $at = 0;
        my @results = map { +{ index => $at++, relevance_score => length($_) / 8 } } @{ $body->{documents} };
        return (200, { results => [reverse @results] });
    }
    return (500, { error => "가" x 400 }) if $path eq "/fail";
    return (200, $body);
}

while (my $client = $listener->accept) {
    binmode($client);
    my $raw = "";
    while (index($raw, "\r\n\r\n") < 0) {
        sysread($client, $raw, 65536, length($raw)) or last;
    }
    my $split = index($raw, "\r\n\r\n");
    if ($split < 0) { close($client); next; }
    my $head = substr($raw, 0, $split);
    my $body = substr($raw, $split + 4);
    my ($length) = $head =~ /\r\nContent-Length: ([0-9]+)/;
    while (defined $length && length($body) < $length) {
        sysread($client, $body, 65536, length($body)) or last;
    }
    my ($path) = $head =~ /^[A-Z]+ (\S+)/;
    my ($status, $value) = answer($path, length($body) ? $codec->decode($body) : undef);
    my $out = $codec->encode($value);
    if ($path eq "/detokenize") {
        my $chunks = join("", map { sprintf("%x\r\n%s\r\n", length($_), $_) } unpack("(a7)*", $out));
        print $client "HTTP/1.1 $status OK\r\nTransfer-Encoding: chunked\r\n\r\n${chunks}0\r\n\r\n";
    } else {
        print $client "HTTP/1.1 $status OK\r\nContent-Length: " . length($out) . "\r\n\r\n$out";
    }
    close($client);
}
