"""Optional actual-browser test of the unlinked staging chooser.
Usage: python tools/vault_selection_chrome_test.py /path/to/sandboxed/chromium
Requires Python Playwright, no network, OS credentials or production UI.
"""
from pathlib import Path
import sys
from playwright.sync_api import sync_playwright

SOURCE = (Path(__file__).resolve().parents[1]/"tests/fixtures/vault_selection_chrome.js").read_text()


def main():
    binary=str(Path(sys.argv[1]).resolve())
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=binary,headless=True,chromium_sandbox=True)
        page=browser.new_page()
        page.set_content("<!doctype html><title>Synthetic trusted selection fixture</title><body></body>")
        page.evaluate("window.messages=[];window.ipc={postMessage:s=>messages.push(JSON.parse(s))}")
        page.add_script_tag(content=SOURCE)
        payload={"token":"a"*32,"origin":"https://fixture.invalid:444","profile":"synthetic-profile",
                 "accounts":[{"id":"b"*32,"username":"<img src=x onerror=alert(1)> synthetic"}]}
        page.evaluate("(p)=>window.lowVaultSelectionResearchOffer(p)",payload)
        row=page.locator("#lowVaultSelectionResearchRows button")
        confirm=page.locator("#lowVaultSelectionResearchConfirm")
        assert row.text_content()==payload["accounts"][0]["username"]
        assert page.locator("#lowVaultSelectionResearchRows img").count()==0
        row.evaluate("el=>el.click()")
        assert confirm.is_disabled()
        confirm.evaluate("el=>{el.disabled=false;el.click()}")
        assert page.evaluate("messages.length")==0
        row.click()
        assert confirm.is_enabled()
        confirm.click()
        assert page.evaluate("messages")==[{"cmd":"vault-selection-research","action":"select",
                                             "token":"a"*32,"id":"b"*32,"confirmed":True}]
        assert not page.locator("#lowVaultSelectionResearch").is_visible()
        page.evaluate("(p)=>window.lowVaultSelectionResearchOffer(p)",{**payload,"origin":"http://fixture.invalid"})
        assert not page.locator("#lowVaultSelectionResearch").is_visible()
        page.evaluate("(p)=>window.lowVaultSelectionResearchOffer(p)",payload)
        page.get_by_role("button",name="Отмена").click()
        assert page.evaluate("messages[1]")=={"cmd":"vault-selection-research","action":"cancel"}
        assert not page.locator("#lowVaultSelectionResearch").is_visible()
        browser.close()
    print("PASS sandboxed Chromium trusted account selection/cancel; synthetic DOM clicks denied, username markup inert, insecure origin excluded, payload token/id only")


if __name__=="__main__":
    main()
