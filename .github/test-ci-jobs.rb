# Guard against silently dropping a suite when regrouping CI jobs.
require "uri"
require "yaml"

jobs = YAML.safe_load_file(File.join(__dir__, "workflows/ci.yml")).fetch("jobs")
platforms = jobs.dig("test", "strategy", "matrix", "os")
abort "Missing platform tests" unless platforms.sort == %w[macos-latest ubuntu-latest windows-latest]
mac = jobs.dig("standalone-macos", "strategy", "matrix", "os")
windows = jobs.dig("standalone-windows", "strategy", "matrix", "os")
abort "Missing native macOS tests" unless mac.sort == %w[macos-15-intel macos-latest]
abort "Missing native Windows tests" unless windows.sort == %w[windows-11-arm windows-latest]
expected_jobs = %w[integration-build quality standalone standalone-macos standalone-windows test]
abort "Unexpected CI jobs" unless jobs.keys.sort == expected_jobs

# The background service's processes run on every platform.
processes = jobs.dig("test", "steps").find { |step| step.fetch("run", "").match?(/service-fixture --test service$/) }
abort "Missing service process tests" unless processes && !processes.key?("if")
abort "Service processes must use the test profile of their platform" unless processes["run"].include?("runner.os != 'Windows' && '--config .github/ci-tests.toml'")

quality = jobs.dig("quality", "steps").filter_map { |step| step["run"] }.join("\n").lines.map(&:strip)
["assets/i18n/update.sh --check", "assets/i18n/update_test.sh"].each do |command|
  abort "Missing #{command}" unless quality.include?(command)
end

# The matrix only gives native coverage when each runner executes its workload.
{ "standalone-macos" => "standalone-macos.sh", "standalone-windows" => "standalone-windows.ps1" }.each do |name, script|
  job = jobs.fetch(name)
  abort "#{name} must run on its matrix OS" unless job["runs-on"] == '${{ matrix.os }}'
  unless job.fetch("steps").any? { |step| step["run"]&.strip == "packaging/ci/#{script}" }
    abort "#{name} must run #{script}"
  end
end

# A missing URL makes the corresponding integration tests skip and pass.
suites = jobs.dig("integration-build", "steps").flat_map do |step|
  env = step.fetch("env", {})
  step.fetch("run", "").scan(/^bash \.github\/integration\.sh (\S+)$/).flatten.map do |name|
    case name
    when "ssh"
      abort "Missing SSH agent coverage" unless env["TABLETIST_TEST_SSH_AGENT"] == "1"
      [name, URI(env.fetch("TABLETIST_TEST_SSH_URL")).port]
    when "postgres"
      [name, URI(env.fetch("TABLETIST_TEST_PG_URL")).port]
    when "mysql", "mariadb"
      [name, URI(env.fetch("TABLETIST_TEST_MYSQL_URL")).port]
    when "proposals"
      abort "Missing strict proposals" unless env["TABLETIST_TEST_PROPOSALS_STRICT"] == "1"
      url = env.fetch("TABLETIST_TEST_MYSQL_URL")
      [name, URI(url).port, URI(url).user, env["TABLETIST_TEST_MYSQL_PARTIAL_REVOKES_URL"] == url]
    when "service"
      url = env["TABLETIST_TEST_PG_URL"]
      next [name, URI(url).port] if url
      abort "Missing strict service proposals" unless env["TABLETIST_TEST_PROPOSALS_STRICT"] == "1"
      url = URI(env.fetch("TABLETIST_TEST_MYSQL_URL"))
      [name, url.port, url.user]
    else
      name
    end
  end
end

expected = [
  "build", ["ssh", 52222], "ssh-agent", ["postgres", 55432], ["service", 55432],
  ["mysql", 53306], ["proposals", 53306, "root", false], ["service", 53306, "root"],
  ["proposals", 53306, "root", true],
  ["mariadb", 53307], ["proposals", 53307, "root", false], ["service", 53307, "root"]
]
abort "Unexpected integration suites #{suites.inspect}" unless suites == expected
