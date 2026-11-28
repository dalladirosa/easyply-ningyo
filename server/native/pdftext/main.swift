import Foundation
import PDFKit

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(EXIT_FAILURE)
}

let bytes = FileHandle.standardInput.readDataToEndOfFile()
guard let document = PDFDocument(data: bytes), !document.isLocked else {
    fail("pdf: unreadable or locked document")
}

let limit = 2 * 1024 * 1024
var written = 0
var hasText = false
for index in 0..<document.pageCount {
    autoreleasepool {
        guard let text = document.page(at: index)?.string, !text.isEmpty else { return }
        let separator = written == 0 ? 0 : 1
        let byteCount = text.utf8.count
        guard byteCount + separator <= limit - written else { fail("pdf text exceeds 2 MiB") }
        if !hasText { hasText = text.rangeOfCharacter(from: CharacterSet.whitespacesAndNewlines.inverted) != nil }
        if separator != 0 { FileHandle.standardOutput.write(Data([0x0a])) }
        FileHandle.standardOutput.write(Data(text.utf8))
        written += separator + byteCount
    }
}
if !hasText { fail("pdf has no selectable text") }
