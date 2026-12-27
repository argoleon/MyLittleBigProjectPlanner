"""The API contract the security scan imports (`just dast`).

ZAP's OpenAPI import sends every operation of the contract, whatever the
context excludes: the operations whose URL an `excludePaths` pattern of
plan.yaml matches are removed first, so the scan never signs itself out
nor changes its own account. Runs in the ZAP image (Python 3, PyYAML).

Usage: python3 contract.py PLAN CONTRACT_IN CONTRACT_OUT BASE_URL
"""

import json
import re
import sys

import yaml

METHODS = {"get", "put", "post", "delete", "options", "head", "patch", "trace"}


def main(plan_path, contract_in, contract_out, base_url):
    with open(plan_path, encoding="utf-8") as plan_file:
        plan = yaml.safe_load(plan_file)
    excluded = [
        re.compile(pattern)
        for context in plan["env"]["contexts"]
        for pattern in context.get("excludePaths", [])
    ]
    with open(contract_in, encoding="utf-8") as contract_file:
        contract = json.load(contract_file)
    kept, removed = 0, []
    for path in list(contract["paths"]):
        # Path parameters as ZAP fills them, a word.
        url = base_url + re.sub(r"\{[^}]+\}", "id", path)
        if any(pattern.fullmatch(url) for pattern in excluded):
            operations = [m.upper() for m in contract["paths"][path] if m in METHODS]
            removed.append(f"{' '.join(operations)} {path}")
            del contract["paths"][path]
        else:
            kept += sum(1 for m in contract["paths"][path] if m in METHODS)
    with open(contract_out, "w", encoding="utf-8") as out:
        json.dump(contract, out)
    print(f"contract: {kept} operations scanned, left out:")
    for line in removed:
        print(f"  {line}")
    if kept == 0 or not removed:
        sys.exit("contract: nothing kept, or nothing left out: check the excludePaths of plan.yaml")


if __name__ == "__main__":
    main(*sys.argv[1:])
